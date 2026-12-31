use super::{Clients, Flow, Frame, Identity, Result, PAYLOAD};
use regex::Regex;
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::sync::LazyLock;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use windows_sys::Win32::Globalization::{NormalizationKC, NormalizeString};

// Inspect the whole compatibility-normalized label before shortening it. A
// sensitive suffix must not leave a visible prefix. No URL, host or identifier
// is a fallback when the first chain entry cannot be shown.
pub(super) fn safe_node(label: &str) -> String {
    static CONTROL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap());
    static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"[:/@\\?=%&#]|(?:\d+[.。]){2}\d|[\p{L}\d-][.。][\p{L}-]|[\p{L}-][.。]\d|",
            r"[a-z0-9_-]{24}|\d{9}|secret|token|passw|passwd|bearer|api[-_ ]?key|",
            r"credential|authorization|cookie|private[-_ ]?key|密钥|密码|令牌"
        ))
        .unwrap()
    });
    if label.is_empty() || label.encode_utf16().take(257).count() > 256 {
        return String::new();
    }
    let clean = CONTROL.replace_all(label, "");
    let name = clean.trim();
    if name.is_empty() {
        return String::new();
    }
    if name.eq_ignore_ascii_case("DIRECT") {
        return "DIRECT".into();
    }
    let input: Vec<_> = name.encode_utf16().collect();
    let mut normalized = [0u16; 1024];
    let len = unsafe {
        NormalizeString(
            NormalizationKC,
            input.as_ptr(),
            input.len() as i32,
            normalized.as_mut_ptr(),
            normalized.len() as i32,
        )
    };
    if len <= 0 {
        return String::new();
    }
    let Ok(check) = String::from_utf16(&normalized[..len as usize]) else {
        return String::new();
    };
    if SENSITIVE.is_match(&check.to_lowercase()) {
        return String::new();
    }
    let mut units = 0;
    let end = name
        .char_indices()
        .find_map(|(i, c)| {
            units += c.len_utf16();
            (units > 64).then_some(i)
        })
        .unwrap_or(name.len());
    name[..end].trim_end().to_owned()
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Number {
    Integer(u64),
    Text(String),
}

impl Number {
    pub(super) fn value(&self) -> Option<u64> {
        match self {
            Self::Integer(n) => Some(*n),
            Self::Text(s) if s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
            Self::Text(_) => None,
        }
    }
}

pub(super) fn timestamp_ns(text: &str) -> Option<u64> {
    if !(20..=35).contains(&text.len()) {
        return None;
    }
    let timestamp = OffsetDateTime::parse(text, &Rfc3339)
        .ok()?
        .unix_timestamp_nanos();
    u64::try_from(timestamp).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Totals<'a> {
    upload_total: Number,
    download_total: Number,
    #[serde(borrow)]
    connections: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    network: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(rename = "sourceIP")]
    source_ip: String,
    source_port: Number,
    inbound_port: Option<Number>,
}

#[derive(Deserialize)]
struct Connection<'a> {
    id: String,
    start: String,
    upload: Number,
    download: Number,
    metadata: Metadata,
    #[serde(borrow)]
    chains: Option<&'a RawValue>,
}

fn first_node(chains: &RawValue) -> Option<String> {
    // RawValue was validated as a whole. Decode only the first item, never
    // expose group names or substitute a later item for a redacted node.
    let items = chains.get().strip_prefix('[')?;
    let label = serde_json::Deserializer::from_str(items)
        .into_iter::<String>()
        .next()?
        .ok()?;
    let safe = safe_node(&label);
    // A shortened or cleaned display name can alias a different real node.
    // Do not allow it to match that node's traffic or cached delay.
    (safe == label || label.eq_ignore_ascii_case("DIRECT")).then_some(safe)
}

impl Connection<'_> {
    fn into_flow(self, port: u16, clients: &Clients) -> Option<Flow> {
        let meta = self.metadata;
        let v6 = match meta.source_ip.as_str() {
            "127.0.0.1" => false,
            "::1" => true,
            _ => return None,
        };
        let client = u16::try_from(meta.source_port.value()?).ok()?;
        if client == 0
            || !meta.network.eq_ignore_ascii_case("tcp")
            || meta.kind.eq_ignore_ascii_case("inner")
        {
            return None;
        }
        // Older cores omit inboundPort. Only accept those rows if the same
        // server PID had this established loopback peer on the selected port.
        let matches = match meta.inbound_port {
            None => clients.contains(&(v6, client)),
            Some(Number::Text(s)) if s.is_empty() => clients.contains(&(v6, client)),
            Some(n) => n.value()? == u64::from(port),
        };
        if !matches
            || !(1..=96).contains(&self.id.len())
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return None;
        }
        Some(Flow {
            id: self.id,
            start: timestamp_ns(&self.start)? / 1_000_000,
            client,
            v6,
            up: self.upload.value()?,
            down: self.download.value()?,
            node: self.chains.and_then(first_node).unwrap_or_default(),
        })
    }
}

struct Connections<'a> {
    port: u16,
    clients: &'a Clients,
}

impl<'de> Visitor<'de> for Connections<'_> {
    type Value = Vec<Flow>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connection array or null")
    }

    fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
        Ok(Vec::new())
    }

    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut rows: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let mut flows = Vec::new();
        while let Some(raw) = rows.next_element::<&'de RawValue>()? {
            if let Ok(row) = serde_json::from_str::<Connection>(raw.get()) {
                if let Some(flow) = row.into_flow(self.port, self.clients) {
                    flows.push(flow);
                }
            }
        }
        Ok(flows)
    }
}

pub(super) fn decode(
    bytes: &[u8],
    port: u16,
    identity: Identity,
    clients: &Clients,
) -> Result<Frame> {
    let totals: Totals = serde_json::from_slice(bytes).map_err(|_| PAYLOAD)?;
    let up = totals.upload_total.value().ok_or(PAYLOAD)?;
    let down = totals.download_total.value().ok_or(PAYLOAD)?;
    let flows = serde_json::Deserializer::from_str(totals.connections.get())
        .deserialize_any(Connections { port, clients })
        .map_err(|_| PAYLOAD)?;
    Ok(Frame {
        identity,
        up,
        down,
        flows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn row() -> Value {
        json!({
            "id": "test_1-A", "start": "2026-01-02T11:02:03.123456789+08:00",
            "upload": "77", "download": 88, "chains": ["East", "Group"],
            "metadata": {
                "network": "TCP", "sourceIP": "127.0.0.1", "sourcePort": "50801",
                "inboundPort": "10808", "host": "unrelated.invalid", "process": "unused.exe"
            }
        })
    }

    fn parse(rows: Value, clients: &Clients) -> Result<Frame> {
        let raw = json!({"uploadTotal": 4294967300u64, "downloadTotal": "7094967301", "connections": rows});
        decode(
            &serde_json::to_vec(&raw).unwrap(),
            10808,
            Identity::new(17),
            clients,
        )
    }

    #[test]
    fn never_matches_a_cleaned_or_shortened_flow_label_to_a_real_node() {
        for label in [
            "East ".to_owned(),
            "E\u{202e}ast".to_owned(),
            "测".repeat(65),
        ] {
            let mut changed = row();
            changed["chains"] = json!([label, "East"]);
            let frame = parse(json!([changed]), &Clients::new()).unwrap();
            assert!(frame.flows[0].node.is_empty());
        }
    }

    #[test]
    fn totals_and_flow_counters_are_independent() {
        let mut v6 = row();
        v6["id"] = json!("v6");
        v6["metadata"]["sourceIP"] = json!("::1");
        v6["metadata"]["sourcePort"] = json!(50802);
        v6["metadata"]["inboundPort"] = json!(10808);
        v6["chains"] = json!(["direct", "Group"]);
        let mut hidden = row();
        hidden["id"] = json!("hidden");
        hidden["chains"] = json!(["a.invalid", "Group"]);
        let frame = parse(json!([row(), v6, hidden, null]), &Clients::new()).unwrap();
        assert_eq!(
            (frame.identity.process, frame.up, frame.down),
            (17, 4294967300, 7094967301)
        );
        assert_eq!(frame.flows.len(), 3);
        let v4 = &frame.flows[0];
        assert_eq!(v4.id, "test_1-A");
        assert_eq!((v4.up, v4.down, v4.client, v4.v6), (77, 88, 50801, false));
        let utc = OffsetDateTime::parse("2026-01-02T03:02:03Z", &Rfc3339).unwrap();
        assert_eq!(v4.start, utc.unix_timestamp() as u64 * 1000 + 123);
        assert_eq!(v4.node, "East");
        assert!(frame.flows[1].v6);
        assert_eq!(frame.flows[1].node, "DIRECT");
        assert!(frame.flows[2].node.is_empty());
    }

    #[test]
    fn missing_inbound_requires_the_exact_local_peer() {
        let mut missing = row();
        missing["metadata"]
            .as_object_mut()
            .unwrap()
            .remove("inboundPort");
        let rows = json!([missing]);
        for client in [(true, 50801), (false, 50802), (false, 50801)] {
            let frame = parse(rows.clone(), &Clients::from([client])).unwrap();
            assert_eq!(frame.flows.len(), usize::from(client == (false, 50801)));
        }
    }

    #[test]
    fn rejects_bad_rows_even_if_the_client_port_is_known() {
        let mut rows = vec![];
        for (key, value) in [
            ("sourceIP", json!("192.0.2.1")),
            ("sourceIP", json!("127.0.0.2")),
            ("sourcePort", json!(0)),
            ("sourcePort", json!(65536)),
            ("network", json!("udp")),
            ("type", json!("Inner")),
            ("inboundPort", json!(8090)),
            ("inboundPort", json!("bad")),
        ] {
            let mut invalid = row();
            invalid["metadata"][key] = value;
            rows.push(invalid);
        }
        for (key, value) in [
            ("id", json!("bad/id")),
            ("start", json!("2026-11-31T05:30:01Z")),
            ("upload", json!(-1)),
            ("download", json!("+12")),
        ] {
            let mut invalid = row();
            invalid[key] = value;
            rows.push(invalid);
        }
        let frame = parse(json!(rows), &Clients::from([(false, 50801)])).unwrap();
        assert!(frame.flows.is_empty());
    }

    #[test]
    fn distinguishes_empty_connections_from_invalid_payloads() {
        let clients = Clients::new();
        assert!(parse(json!(null), &clients).unwrap().flows.is_empty());
        assert!(parse(json!([]), &clients).unwrap().flows.is_empty());
        assert!(matches!(parse(json!({}), &clients), Err(PAYLOAD)));
        for body in [
            r#"{"connections":[]}"#,
            r#"{"uploadTotal":1,"downloadTotal":2}"#,
            r#"{"uploadTotal":"-1","downloadTotal":2,"connections":[]}"#,
            r#"{"uploadTotal":0,"downloadTotal":1,"connections":[],"connections":null}"#,
        ] {
            assert!(matches!(
                decode(body.as_bytes(), 10808, Identity::new(17), &clients),
                Err(PAYLOAD)
            ));
        }
    }

    #[test]
    fn filters_sensitive_content_before_truncating_on_utf16_boundaries() {
        for raw in [
            "192.0.2.1",
            "[2001:db8::1]",
            "example.invalid",
            "域名。测试",
            "https://server",
            "user@host",
            "ｔｏｋｅｎ",
            "密钥",
            "Api-Key",
            "abc123456789",
            "12345678-aaaa-bbbb-cccc-abcdefabcdef",
            "abcdefghijklmnopqrstuvwxyz",
            "example\u{202e}.invalid",
            "x＠y",
            "foo\\bar",
            "a\u{0000}pi key",
        ] {
            assert!(safe_node(raw).is_empty());
        }
        assert!(safe_node(&format!("{} token", "测".repeat(72))).is_empty());
        assert_eq!(safe_node(" E\n\u{202e}ast "), "East");
        assert_eq!(safe_node(" 東京 01 "), "東京 01");
        assert_eq!(safe_node(" DiRECT "), "DIRECT");
        assert_eq!(safe_node(&"🟠".repeat(35)), "🟠".repeat(32));
    }
}
