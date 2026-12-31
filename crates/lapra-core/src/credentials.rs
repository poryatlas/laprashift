//! Versioned references to secrets managed by the native OS credential store.
//! The caller validates the exact receiver and serializes writers. Only the
//! address and version belong in preferences, never the secret itself.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreError {
    Missing,
    Unavailable,
}

impl StoreError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Missing => "missing_key",
            Self::Unavailable => "vault",
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Entry<'a> {
    pub address: &'a str,
    pub version: u64,
}

/// Implementations must scope entries to the current user and this application.
/// A missing entry may be reported by any operation, including deletion.
pub trait CredentialStore {
    fn read(&self, entry: Entry<'_>) -> Result<String, StoreError>;
    fn write(&self, entry: Entry<'_>, value: &str) -> Result<(), StoreError>;
    fn remove(&self, entry: Entry<'_>) -> Result<(), StoreError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cleanup {
    Complete,
    Failed,
}

type CommitResult = Result<(), &'static str>;

impl Entry<'_> {
    fn cleanup(self, store: &impl CredentialStore) -> Cleanup {
        match store.remove(self) {
            Ok(()) | Err(StoreError::Missing) => Cleanup::Complete,
            Err(StoreError::Unavailable) => Cleanup::Failed,
        }
    }

    /// Write a distinct new entry before committing the updated preferences.
    /// A failed commit leaves the previous credential active. A cleanup failure
    /// after commit is a warning, not a reason to replay the write.
    pub fn replace(
        self,
        store: &impl CredentialStore,
        previous: Option<u64>,
        value: &str,
        commit: impl FnOnce() -> CommitResult,
    ) -> Result<Cleanup, &'static str> {
        if self.address.is_empty()
            || self.version == 0
            || value.is_empty()
            || previous.is_some_and(|id| id == 0 || id >= self.version)
        {
            return Err("invalid");
        }
        store.write(self, value).map_err(|_| "vault")?;
        if let Err(error) = commit() {
            return Err(match self.cleanup(store) {
                Cleanup::Complete => error,
                Cleanup::Failed => "rollback_failed",
            });
        }
        Ok(previous.map_or(Cleanup::Complete, |version| {
            Self { version, ..self }.cleanup(store)
        }))
    }

    /// Drop the reference first. A failed settings write must never delete
    /// the credential still needed by the active configuration.
    pub fn forget(
        self,
        store: &impl CredentialStore,
        commit: impl FnOnce() -> CommitResult,
    ) -> Result<Cleanup, &'static str> {
        if self.address.is_empty() || self.version == 0 {
            return Err("invalid");
        }
        commit()?;
        Ok(self.cleanup(store))
    }
}

#[cfg(test)]
mod tests;
