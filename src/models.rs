use chrono::NaiveDate;
use serde::{Deserialize, Deserializer};
use std::str::FromStr;

// Empty XML elements are common in these feeds; malformed nonempty values must
// still fail rather than being mistaken for unavailable measurements.
fn optional_number<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr,
    T::Err: std::fmt::Display,
{
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => value.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

fn optional_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.filter(|value| !value.trim().is_empty()))
}

/// Forecasts indexed by date.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename = "forecasts")]
pub struct Forecasts {
    #[serde(rename = "forecast", default)]
    pub forecasts: Vec<Forecast>,
}

/// A forecast for one date.
#[derive(Debug, Clone, Deserialize)]
pub struct Forecast {
    #[serde(rename = "@date")]
    pub date: NaiveDate,
    pub night: Option<ForecastPeriod>,
    pub day: Option<ForecastPeriod>,
}

/// Forecast for a day or night. Temperatures are in degrees Celsius.
#[derive(Debug, Clone, Deserialize)]
pub struct ForecastPeriod {
    #[serde(default, deserialize_with = "optional_text")]
    pub phenomenon: Option<String>,
    #[serde(rename = "tempmin", default, deserialize_with = "optional_number")]
    pub temperature_min: Option<f64>,
    #[serde(rename = "tempmax", default, deserialize_with = "optional_number")]
    pub temperature_max: Option<f64>,
    #[serde(default, deserialize_with = "optional_text")]
    pub text: Option<String>,
    #[serde(rename = "place", default)]
    pub places: Vec<ForecastPlace>,
    #[serde(rename = "wind", default)]
    pub winds: Vec<ForecastWind>,
    #[serde(default, deserialize_with = "optional_text")]
    pub sea: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub peipsi: Option<String>,
}

/// Local forecast at a named place.
#[derive(Debug, Clone, Deserialize)]
pub struct ForecastPlace {
    pub name: String,
    #[serde(default, deserialize_with = "optional_text")]
    pub phenomenon: Option<String>,
    #[serde(rename = "tempmin", default, deserialize_with = "optional_number")]
    pub temperature_min: Option<f64>,
    #[serde(rename = "tempmax", default, deserialize_with = "optional_number")]
    pub temperature_max: Option<f64>,
}

/// Wind forecast at a named place, with speeds in metres per second.
#[derive(Debug, Clone, Deserialize)]
pub struct ForecastWind {
    pub name: String,
    #[serde(default, deserialize_with = "optional_text")]
    pub direction: Option<String>,
    #[serde(rename = "speedmin", default, deserialize_with = "optional_number")]
    pub speed_min: Option<f64>,
    #[serde(rename = "speedmax", default, deserialize_with = "optional_number")]
    pub speed_max: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub gust: Option<f64>,
}

/// Active warnings. An empty list means no warnings were published.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename = "warnings")]
pub struct Warnings {
    #[serde(rename = "warning", default)]
    pub warnings: Vec<Warning>,
}

/// A warning with its published area and text in both languages.
#[derive(Debug, Clone, Deserialize)]
pub struct Warning {
    /// Unix timestamp in seconds.
    #[serde(default, deserialize_with = "optional_number")]
    pub timestamp: Option<i64>,
    #[serde(default, deserialize_with = "optional_text")]
    pub area_est: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub area_eng: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub content_est: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub content_eng: Option<String>,
}

/// Estonian station observations.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename = "observations")]
pub struct Observations {
    /// Unix timestamp in seconds.
    #[serde(rename = "@timestamp")]
    pub timestamp: i64,
    #[serde(rename = "station", default)]
    pub stations: Vec<Station>,
}

/// Measurements at a station. Missing readings are `None`.
#[derive(Debug, Clone, Deserialize)]
pub struct Station {
    pub name: String,
    /// WMO station code, kept as text to preserve leading zeroes.
    #[serde(default, deserialize_with = "optional_text")]
    pub wmocode: Option<String>,
    /// Longitude and latitude in degrees.
    #[serde(default, deserialize_with = "optional_number")]
    pub longitude: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub latitude: Option<f64>,
    #[serde(default, deserialize_with = "optional_text")]
    pub phenomenon: Option<String>,
    /// Visibility in kilometres.
    #[serde(default, deserialize_with = "optional_number")]
    pub visibility: Option<f64>,
    /// Precipitation in millimetres over the last hour.
    #[serde(default, deserialize_with = "optional_number")]
    pub precipitations: Option<f64>,
    /// Air pressure in hPa.
    #[serde(default, deserialize_with = "optional_number")]
    pub airpressure: Option<f64>,
    /// Relative humidity in percent.
    #[serde(default, deserialize_with = "optional_number")]
    pub relativehumidity: Option<f64>,
    /// Air temperature in degrees Celsius.
    #[serde(default, deserialize_with = "optional_number")]
    pub airtemperature: Option<f64>,
    /// Wind direction in degrees.
    #[serde(default, deserialize_with = "optional_number")]
    pub winddirection: Option<f64>,
    /// Mean wind speed in metres per second.
    #[serde(default, deserialize_with = "optional_number")]
    pub windspeed: Option<f64>,
    /// Maximum wind speed in metres per second.
    #[serde(default, deserialize_with = "optional_number")]
    pub windspeedmax: Option<f64>,
    /// Inland water level in centimetres.
    #[serde(default, deserialize_with = "optional_number")]
    pub waterlevel: Option<f64>,
    /// Sea water level in centimetres, EH2000.
    #[serde(default, deserialize_with = "optional_number")]
    pub waterlevel_eh2000: Option<f64>,
    /// Water temperature in degrees Celsius.
    #[serde(default, deserialize_with = "optional_number")]
    pub watertemperature: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub uvindex: Option<f64>,
    /// Accumulated daily sunshine in minutes.
    #[serde(default, deserialize_with = "optional_number")]
    pub sunshineduration: Option<f64>,
    /// Hourly average global radiation in W/m².
    #[serde(default, deserialize_with = "optional_number")]
    pub globalradiation: Option<f64>,
}

/// Observations from European cities.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename = "weather")]
pub struct EuropeanWeather {
    /// Unix timestamp in seconds.
    #[serde(rename = "@timestamp_gmt")]
    pub timestamp: i64,
    #[serde(rename = "station", default)]
    pub stations: Vec<EuropeanStation>,
}

/// City observation. Coded values retain the codes provided by the service.
#[derive(Debug, Clone, Deserialize)]
pub struct EuropeanStation {
    #[serde(default, deserialize_with = "optional_text")]
    pub code: Option<String>,
    pub name_est: String,
    pub name_eng: String,
    /// Wind speed in m/s.
    #[serde(default, deserialize_with = "optional_number")]
    pub wind: Option<f64>,
    /// Wind direction in degrees.
    #[serde(default, deserialize_with = "optional_number")]
    pub winddirection: Option<f64>,
    /// Temperature in degrees Celsius.
    #[serde(default, deserialize_with = "optional_number")]
    pub temperature: Option<f64>,
    /// Dew point in degrees Celsius.
    #[serde(default, deserialize_with = "optional_number")]
    pub dewpoint: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub relativehumidity: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub precipitations: Option<f64>,
    /// Precipitation period in hours.
    #[serde(default, deserialize_with = "optional_number")]
    pub precipitationsperiod: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub presentweather: Option<i32>,
    /// Pressure in hPa.
    #[serde(default, deserialize_with = "optional_number")]
    pub pressure: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub pressuretendency: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub pressurechange: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudcovertotal: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudcoverlow: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudbase: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudtypelow: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudtypemed: Option<i32>,
    #[serde(default, deserialize_with = "optional_number")]
    pub cloudtypehigh: Option<i32>,
    /// The service's visibility description, including its unit.
    #[serde(default, deserialize_with = "optional_text")]
    pub visibility: Option<String>,
    #[serde(default, deserialize_with = "optional_number")]
    pub mode: Option<i32>,
}
