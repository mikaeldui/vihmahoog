use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn forecast_and_warnings() {
    let xml = br#"<forecasts><forecast date="2026-02-01"><night>
        <phenomenon>Snow</phenomenon><tempmin>-4</tempmin><tempmax>1</tempmax>
        <place><name>Tartu</name><tempmin>-3</tempmin></place>
        <wind><name>Test</name><speedmin>1</speedmin><speedmax>3</speedmax><gust/></wind>
        </night><day><text>Sunny</text></day></forecast></forecasts>"#;
    let forecast: Forecasts = parse(xml, "forecasts").unwrap();
    let night = forecast.forecasts[0].night.as_ref().unwrap();
    assert_eq!(night.temperature_min, Some(-4.0));
    assert_eq!(night.places[0].temperature_min, Some(-3.0));
    assert_eq!(night.winds[0].gust, None);
    assert_eq!(forecast.forecasts[0].date.to_string(), "2026-02-01");

    let warnings: Warnings = parse(br#"<warnings/>"#, "warnings").unwrap();
    assert!(warnings.warnings.is_empty());
    let warnings: Warnings = parse(
        br#"<warnings><warning><timestamp>123</timestamp>
        <area_est>Harju</area_est><area_eng>Harju county</area_eng>
        <content_est>Tuul</content_est><content_eng>Wind</content_eng>
        </warning></warnings>"#,
        "warnings",
    )
    .unwrap();
    assert_eq!(warnings.warnings[0].timestamp, Some(123));
    assert_eq!(warnings.warnings[0].content_eng.as_deref(), Some("Wind"));
}

#[test]
fn station_optional_and_invalid_values() {
    let xml = br#"<observations timestamp="123"><station><name>Test</name>
        <wmocode>01234</wmocode><longitude>24.5</longitude><latitude>58</latitude>
        <airtemperature>-2.5</airtemperature><relativehumidity>96.4</relativehumidity>
        <windspeed/><waterlevel_eh2000>-28</waterlevel_eh2000>
        </station></observations>"#;
    let observations: Observations = parse(xml, "observations").unwrap();
    let station = &observations.stations[0];
    assert_eq!(station.wmocode.as_deref(), Some("01234"));
    assert_eq!(station.airtemperature, Some(-2.5));
    assert_eq!(station.relativehumidity, Some(96.4));
    assert_eq!(station.windspeed, None);
    assert_eq!(station.waterlevel_eh2000, Some(-28.0));
    let empty: Observations = parse(
        br#"<observations timestamp="1"><station><name>X</name>
        <wmocode/><phenomenon> </phenomenon></station></observations>"#,
        "observations",
    )
    .unwrap();
    assert_eq!(empty.stations[0].wmocode, None);
    assert_eq!(empty.stations[0].phenomenon, None);
    assert!(parse::<Observations>(
        br#"<observations timestamp="1"><station><name>X</name>
        <windspeed>bad</windspeed></station></observations>"#,
        "observations"
    )
    .is_err());
    assert!(parse::<Warnings>(b"<html/>", "warnings").is_err());
}

#[test]
fn city_values_with_attributes_and_latin1() {
    let xml =
        b"<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><weather timestamp_gmt=\"123\"><station>\
        <code>0030</code><name_est>M\xfcnchen</name_est><name_eng>Munich</name_eng>\
        <wind units=\"m/s\">1</wind><temperature units=\"C\">-2.5</temperature>\
        <precipitations units=\"mm\"></precipitations><visibility>4,7 km</visibility>\
        <cloudbase>3</cloudbase></station></weather>";
    let weather: EuropeanWeather = parse(xml, "weather").unwrap();
    let city = &weather.stations[0];
    assert_eq!(city.name_est, "München");
    assert_eq!(city.code.as_deref(), Some("0030"));
    assert_eq!(city.wind, Some(1.0));
    assert_eq!(city.temperature, Some(-2.5));
    assert_eq!(city.precipitations, None);
    assert_eq!(city.visibility.as_deref(), Some("4,7 km"));
    assert_eq!(city.cloudbase, Some(3));
}

#[tokio::test]
async fn http_status_is_reported() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = [0; 1024];
        let read = stream.read(&mut buf).await.unwrap();
        assert!(read > 0);
        stream
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    });
    let result: Result<Warnings, _> = Client::new().get_url(&url, "warnings").await;
    assert!(matches!(result, Err(Error::Http(_))));
    server.await.unwrap();
}

#[tokio::test]
#[ignore = "requires network access to the upstream service"]
async fn live_feeds() {
    let client = Client::new();
    assert!(!client.forecast().await.unwrap().forecasts.is_empty());
    client.warnings().await.unwrap();
    assert!(!client.observations().await.unwrap().stations.is_empty());
    assert!(!client.european_cities().await.unwrap().stations.is_empty());
}
