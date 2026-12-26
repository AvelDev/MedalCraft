//! Files from the network.
use super::{Error, Result, Source};
use async_trait::async_trait;
use std::time::Duration;

pub struct Https(reqwest::Client);

impl Https {
    pub fn new() -> Result<Self> {
        reqwest::Client::builder()
            // Also for the places that a server points to.
            .https_only(true)
            .user_agent("MedalCraft")
            .connect_timeout(Duration::from_secs(20))
            // Without news, not for the whole file.
            .read_timeout(Duration::from_secs(60))
            .build()
            .map(Self)
            .map_err(failed)
    }
}

/// The address stays out of the logs.
fn failed(e: reqwest::Error) -> Error {
    Error::Network(e.without_url().to_string())
}

#[async_trait]
impl Source for Https {
    async fn read(
        &self,
        address: &str,
        take: &mut (dyn for<'b> FnMut(&'b [u8]) -> Result<()> + Send),
    ) -> Result<()> {
        let answer = self.0.get(address).send().await.map_err(failed)?;
        let mut answer = answer.error_for_status().map_err(failed)?;
        while let Some(piece) = answer.chunk().await.map_err(failed)? {
            take(&piece)?;
        }
        Ok(())
    }
}
