//! twitch: the real HTTP and keychain behind the `Http` and `Keychain` seams.

use crate::seams::{BoxFuture, FetchError, Http, HttpRequest, HttpResponse, Keychain, KeychainError};

/// The keychain's service name; each secret is an account under it.
pub const KEYCHAIN_SERVICE: &str = "pallago";

pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    pub fn new() -> ReqwestHttp {
        todo!("U1")
    }
}

impl Default for ReqwestHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for ReqwestHttp {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, FetchError>> {
        let _ = (request, &self.client);
        todo!("U1")
    }
}

/// The OS keychain through the `keyring` crate.
pub struct OsKeychain;

impl Keychain for OsKeychain {
    fn get(&self, key: &str) -> Result<Option<String>, KeychainError> {
        let _ = key;
        todo!("U1")
    }
    fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        let _ = (key, secret);
        todo!("U1")
    }
    fn delete(&self, key: &str) -> Result<(), KeychainError> {
        let _ = key;
        todo!("U1")
    }
}
