//! Reduce passive proxy history to a timestamp and delay for explicitly
//! requested nodes. Never expose the provider, aliases or test destinations.
use super::payload::{safe_node, timestamp_ns, Number};
use super::{Delays, Result, PAYLOAD};
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, HashSet};
use std::fmt;

const MAX_AGE: u64 = 10 * 60 * 1000;
const NS_PER_MS: u64 = 1_000_000;

pub(super) fn eligible(node: &str) -> bool {
    !node.is_empty()
        && safe_node(node) == node
        && !matches!(
            node.to_ascii_lowercase().as_str(),
            "direct"
                | "reject"
                | "reject-drop"
                | "pass"
                | "compatible"
                | "global"
                | "unknown"
                | "unknown node"
                | "未知节点"
        )
}

// Only physical outbound adapters. Group, relay and built-in policy histories
// may refer to a different endpoint from the first connection chain entry.
fn supported(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "ss" | "shadowsocks"
            | "ssr"
            | "shadowsocksr"
            | "vmess"
            | "vless"
            | "trojan"
            | "snell"
            | "http"
            | "socks5"
            | "wireguard"
            | "hysteria"
            | "hysteria2"
            | "tuic"
            | "ssh"
            | "mieru"
            | "anytls"
    )
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    proxies: &'a RawValue,
}

#[derive(Deserialize)]
struct Proxy<'a> {
    name: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "provider-name", alias = "providerName")]
    provider: Option<String>,
    alive: Option<bool>,
    #[serde(borrow)]
    history: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Point {
    time: String,
    delay: Number,
}

struct Latest(u64);

impl<'de> Visitor<'de> for Latest {
    type Value = Option<Vec<(u64, u32)>>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("delay history")
    }

    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut rows: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let now = self.0.saturating_mul(NS_PER_MS);
        let mut points = BTreeMap::new();
        while let Some(raw) = rows.next_element::<&'de RawValue>()? {
            let Ok(point) = serde_json::from_str::<Point>(raw.get()) else {
                continue;
            };
            let Some(time) = timestamp_ns(&point.time) else {
                continue;
            };
            let Some(delay) = point.delay.value().and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            if time > now || now - time > MAX_AGE * NS_PER_MS || delay > i32::MAX as u32 {
                continue;
            }
            // Compare before rounding to milliseconds. A timeout or ambiguity
            // at the latest timestamp supersedes all older successes.
            let key = time / NS_PER_MS;
            match points.get(&key).copied() {
                Some((previous, _)) if previous > time => {}
                Some((previous, value)) if previous == time && delay != value => {
                    points.insert(key, (time, 0));
                }
                _ => {
                    points.insert(key, (time, delay));
                }
            }
            if points.len() > 64 {
                points.pop_first();
            }
        }
        // Preserve intervening low readings and internal timeouts so a
        // refresh cannot accidentally join two separate high runs.
        if points
            .last_key_value()
            .is_none_or(|(_, (_, delay))| *delay == 0)
        {
            return Ok(None);
        }
        Ok(Some(
            points
                .into_iter()
                .map(|(stamp, (_, delay))| (stamp, delay))
                .collect(),
        ))
    }
}

struct Proxies {
    at: u64,
    wanted: HashSet<String>,
}

impl<'de> Visitor<'de> for Proxies {
    type Value = Delays;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("proxy dictionary")
    }

    fn visit_map<A: MapAccess<'de>>(
        mut self,
        mut entries: A,
    ) -> std::result::Result<Delays, A::Error> {
        let mut values = Delays::new();
        // A map deserialized into a collection would lose duplicate JSON keys.
        // Remove both sides of an alias, even if the exact entry appears later.
        while let Some((key, proxy)) = entries.next_entry::<String, Proxy<'de>>()? {
            let name = proxy.name.as_deref().unwrap_or_default();
            let label = safe_node(&key);
            if name != key || key != label {
                for ambiguous in [label, safe_node(name)] {
                    self.wanted.remove(&ambiguous);
                    values.remove(&ambiguous);
                }
                continue;
            }
            if !self.wanted.remove(&key) {
                values.remove(&key);
                continue;
            }
            if !proxy.kind.as_deref().is_some_and(supported)
                || proxy
                    .provider
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case("duplicate"))
                || proxy.alive == Some(false)
            {
                continue;
            }
            let Some(history) = proxy.history else {
                continue;
            };
            let record =
                serde_json::Deserializer::from_str(history.get()).deserialize_seq(Latest(self.at));
            if let Ok(Some(point)) = record {
                values.insert(key, point);
            }
        }
        Ok(values)
    }
}

pub(super) fn decode(bytes: &[u8], at: u64, wanted: HashSet<String>) -> Result<Delays> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| PAYLOAD)?;
    serde_json::Deserializer::from_str(envelope.proxies.get())
        .deserialize_map(Proxies { at, wanted })
        .map_err(|_| PAYLOAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn now() -> u64 {
        timestamp_ns("2026-01-02T03:04:05Z").unwrap() / NS_PER_MS
    }

    fn proxy(name: &str) -> Value {
        json!({
            "name": name, "type": "VLESS", "provider-name": "fixture",
            "history": [{"time":"2026-01-02T03:04:00Z", "delay":125}],
            "extra": {"unused.invalid": {}}
        })
    }

    fn parse(entries: Value, nodes: &[&str]) -> Delays {
        let bytes = serde_json::to_vec(&json!({"proxies": entries})).unwrap();
        let wanted = nodes
            .iter()
            .filter(|n| eligible(n))
            .map(|n| (*n).to_owned())
            .collect();
        decode(&bytes, now(), wanted).unwrap()
    }

    #[test]
    fn selects_the_latest_real_measurement_with_nanosecond_precision() {
        let mut east = proxy("East");
        east["history"] = json!([
            {"time":"2026-01-02T11:04:04.531999999+08:00","delay":"150"},
            {"time":"2026-01-02T03:04:04.531123456Z","delay":0},
            {"time":"2026-01-02T03:04:03Z","delay":17},
            {"time":"2026-01-02T03:04:05.000000001Z","delay":999},
            {"time":"2026-01-02T03:04:05Z","delay":-1},
            {"time":"2026-01-02T03:04:05Z","delay":4294967296u64},
            {"time":"invalid","delay":123}, null
        ]);
        let mut west = proxy("West");
        west["type"] = json!("Shadowsocks");
        west["history"] = json!([{"time":"2026-01-02T02:54:05Z","delay":35}]);
        let entries = json!({"East":east, "West":west, "Unrequested":proxy("Unrequested")});
        assert_eq!(
            parse(entries, &["East", "West"]),
            Delays::from([
                ("East".into(), vec![(now() - 2000, 17), (now() - 469, 150)]),
                ("West".into(), vec![(now() - MAX_AGE, 35)]),
            ])
        );
    }

    #[test]
    fn no_stale_future_timed_out_or_ambiguous_reading_is_returned() {
        for points in [
            json!([{"time":"2026-01-02T02:54:04.999999999Z","delay":2}]),
            json!([{"time":"2026-01-02T03:04:06Z","delay":2}]),
            json!([{"time":"2026-01-02T03:04:04Z","delay":0},
                   {"time":"2026-01-02T03:04:00Z","delay":10}]),
            json!([{"time":"2026-01-02T03:04:04Z","delay":10},
                   {"time":"2026-01-02T03:04:04Z","delay":15}]),
            json!([]),
            json!({}),
        ] {
            let mut entry = proxy("West");
            entry["history"] = points;
            assert!(parse(json!({"West":entry}), &["West"]).is_empty());
        }
    }

    #[test]
    fn rejects_duplicates_and_aliases_regardless_of_iteration_order() {
        let east = proxy("East");
        let dup = format!(r#"{{"proxies":{{"East":{east},"East":{east}}}}}"#);
        assert!(
            decode(dup.as_bytes(), now(), HashSet::from(["East".into()]))
                .unwrap()
                .is_empty()
        );
        for ambiguous in ["Alias", "Z", "East ", "E\u{202e}ast"] {
            let mut entries = json!({"East":east});
            entries[ambiguous] = proxy(if ambiguous.starts_with('E') {
                ambiguous
            } else {
                "East"
            });
            assert!(parse(entries, &["East", ambiguous]).is_empty());
        }
        let label = "测".repeat(64);
        let long = "测".repeat(65);
        let mut entries = json!({});
        entries[&label] = proxy(&label);
        entries[&long] = proxy(&long);
        assert!(parse(entries, &[&label]).is_empty());
    }

    #[test]
    fn ignores_ineligible_nodes_providers_and_policy_groups() {
        for label in [
            "DIRECT",
            "direct",
            "未知节点",
            "",
            "example.invalid",
            "abc@host",
            "token",
            " East",
        ] {
            assert!(!eligible(label));
        }
        for kind in [
            "Selector",
            "URLTest",
            "Direct",
            "Reject",
            "Relay",
            "LoadBalance",
            "unknown",
        ] {
            let mut group = proxy("East");
            group["type"] = json!(kind);
            assert!(parse(json!({"East":group}), &["East"]).is_empty());
        }
        for provider in ["providerName", "provider-name"] {
            let mut duplicate = proxy("East");
            duplicate.as_object_mut().unwrap().remove("provider-name");
            duplicate[provider] = json!("DuPLiCaTe");
            assert!(parse(json!({"East":duplicate}), &["East"]).is_empty());
        }
        let mut dead = proxy("East");
        dead["alive"] = json!(false);
        assert!(parse(json!({"East":dead}), &["East"]).is_empty());
    }

    #[test]
    fn malformed_envelopes_do_not_produce_history() {
        for invalid in [
            r#"{}"#,
            r#"{"proxies":[]}"#,
            r#"{"proxies":null}"#,
            r#"{"proxies":{},"proxies":{}}"#,
        ] {
            assert_eq!(
                decode(invalid.as_bytes(), now(), HashSet::new()),
                Err(PAYLOAD)
            );
        }
    }
}
