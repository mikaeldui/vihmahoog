//! Strongly typed client for the Estonian Environment Agency's weather feeds.
//!
//! Data users must credit the Estonian Environment Agency and link to
//! <https://www.ilmateenistus.ee/>.

mod models;

pub use models::*;

use serde::de::DeserializeOwned;
use std::io::Read;

const BASE_URL: &str = "https://ilmateenistus.ee/ilma_andmed/xml/";

/// Errors returned by the client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The HTTP request failed or returned an unsuccessful status.
    #[error("weather service request failed: {0}")]
    Http(#[from] reqwest::Error),
    /// The response was not a valid instance of the expected XML feed.
    #[error("invalid weather service XML: {0}")]
    Xml(#[from] quick_xml::DeError),
    /// The XML character encoding could not be decoded.
    #[error("could not decode weather service XML: {0}")]
    Decode(#[from] std::io::Error),
    /// The XML declaration specified an unsupported or malformed encoding.
    #[error("unsupported or malformed XML encoding declaration")]
    UnsupportedEncoding,
    /// The XML document did not have the expected root element.
    #[error("expected XML root element {expected}")]
    UnexpectedRoot {
        /// Root element expected for this feed.
        expected: &'static str,
    },
}

/// An asynchronous client. Cloning it reuses the underlying connection pool.
#[derive(Clone, Debug, Default)]
pub struct Client {
    http: reqwest::Client,
}

impl Client {
    /// Create a client with the default HTTP configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a configured HTTP client (for example, to set timeouts or a proxy).
    pub fn with_http_client(http: reqwest::Client) -> Self {
        Self { http }
    }

    /// Forecast for Estonia, in English.
    pub async fn forecast(&self) -> Result<Forecasts, Error> {
        self.get("forecast.php?lang=eng", "forecasts").await
    }

    /// Active warnings, in Estonian and English.
    pub async fn warnings(&self) -> Result<Warnings, Error> {
        self.get("hoiatus.php", "warnings").await
    }

    /// Current observations from Estonian stations.
    pub async fn observations(&self) -> Result<Observations, Error> {
        self.get("observations.php", "observations").await
    }

    /// Current observations from European cities.
    pub async fn european_cities(&self) -> Result<EuropeanWeather, Error> {
        self.get("maailma_linnad.php", "weather").await
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, root: &'static str) -> Result<T, Error> {
        self.get_url(&format!("{BASE_URL}{path}"), root).await
    }

    async fn get_url<T: DeserializeOwned>(
        &self,
        url: &str,
        root: &'static str,
    ) -> Result<T, Error> {
        let response = self
            .http
            .get(url)
            .header(
                reqwest::header::USER_AGENT,
                concat!("vihmahoog/", env!("CARGO_PKG_VERSION")),
            )
            .send()
            .await?;
        let bytes = response.error_for_status()?.bytes().await?;
        parse(&bytes, root)
    }
}

fn parse<T: DeserializeOwned>(bytes: &[u8], root: &'static str) -> Result<T, Error> {
    let mut declaration_reader = quick_xml::Reader::from_reader(bytes);
    let encoding = match declaration_reader.read_event() {
        Ok(quick_xml::events::Event::Decl(decl)) if decl.encoding().is_some() => {
            Some(decl.encoder().ok_or(Error::UnsupportedEncoding)?)
        }
        Ok(_) => None,
        Err(error) => return Err(Error::Xml(error.into())),
    };
    let mut decoded = Vec::new();
    let mut decoder = quick_xml::encoding::DecodingReader::new(bytes);
    if let Some(encoding) = encoding {
        decoder.set_encoding(encoding);
    }
    decoder.read_to_end(&mut decoded)?;
    let mut reader = quick_xml::Reader::from_reader(decoded.as_slice());
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(e) | quick_xml::events::Event::Empty(e)) => {
                if e.name().as_ref() != root {
                    return Err(Error::UnexpectedRoot { expected: root });
                }
                break;
            }
            Ok(quick_xml::events::Event::Eof) => {
                return Err(Error::UnexpectedRoot { expected: root })
            }
            Err(error) => return Err(Error::Xml(error.into())),
            _ => {}
        }
    }
    Ok(quick_xml::de::from_reader(decoded.as_slice())?)
}

#[cfg(test)]
mod tests;
