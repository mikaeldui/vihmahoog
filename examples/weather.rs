//! A terminal dashboard for the four weather feeds.
use std::{
    collections::BTreeSet,
    error::Error,
    io::{self, stdout},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
    Frame, Terminal,
};
use serde::Deserialize;
use vihmahoog::{
    Client, EuropeanWeather, ForecastPeriod, Forecasts, Observations, Station, Warnings,
};

type Feed<T> = Result<T, String>;

struct Data {
    forecast: Feed<Forecasts>,
    warnings: Feed<Warnings>,
    observations: Feed<Observations>,
    cities: Feed<EuropeanWeather>,
}

#[derive(Deserialize)]
struct Location {
    success: bool,
    city: Option<String>,
    country_code: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    National,
    Forecast(String),
    City(String),
}

impl Place {
    fn label(&self) -> &str {
        match self {
            Self::National => "Estonia",
            Self::Forecast(name) | Self::City(name) => name,
        }
    }
}

struct Loaded {
    data: Data,
    location: Option<Feed<Location>>,
}

struct App {
    data: Option<Data>,
    place: Place,
    status: String,
    searching: bool,
    warning_view: bool,
    warning_scroll: u16,
    query: String,
    selected: usize,
    scroll: u16,
    pending: Option<Receiver<Loaded>>,
    no_location: bool,
}

impl App {
    fn new(no_location: bool) -> Self {
        let mut app = Self {
            data: None,
            place: Place::National,
            status: "Loading weather feeds...".into(),
            searching: false,
            warning_view: false,
            warning_scroll: 0,
            query: String::new(),
            selected: 0,
            scroll: 0,
            pending: None,
            no_location,
        };
        app.refresh(true);
        app
    }

    fn refresh(&mut self, startup: bool) {
        if self.pending.is_some() {
            return;
        }
        self.status = "Loading weather feeds...".into();
        let locate = startup && !self.no_location;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Runtime::new() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let message = format!("Could not start network runtime: {error}");
                    let _ = tx.send(Loaded {
                        data: Data {
                            forecast: Err(message.clone()),
                            warnings: Err(message.clone()),
                            observations: Err(message.clone()),
                            cities: Err(message.clone()),
                        },
                        location: locate.then_some(Err(message)),
                    });
                    return;
                }
            };
            let loaded = runtime.block_on(async {
                let http = reqwest::Client::builder()
                    .timeout(Duration::from_secs(12))
                    .build();
                let http = match http {
                    Ok(http) => http,
                    Err(error) => {
                        let message = format!("Could not create HTTP client: {error}");
                        return Loaded {
                            data: Data {
                                forecast: Err(message.clone()),
                                warnings: Err(message.clone()),
                                observations: Err(message.clone()),
                                cities: Err(message.clone()),
                            },
                            location: locate.then_some(Err(message)),
                        };
                    }
                };
                let client = Client::with_http_client(http.clone());
                let location = async {
                    if !locate {
                        return None;
                    }
                    Some(
                        async {
                            let response = http
                                .get("https://ipwho.is/")
                                .send()
                                .await?
                                .error_for_status()?
                                .json::<Location>()
                                .await?;
                            Ok::<_, reqwest::Error>(response)
                        }
                        .await
                        .map_err(|error| error.to_string()),
                    )
                };
                let (forecast, warnings, observations, cities, location) = tokio::join!(
                    client.forecast(),
                    client.warnings(),
                    client.observations(),
                    client.european_cities(),
                    location
                );
                Loaded {
                    data: Data {
                        forecast: forecast.map_err(|e| e.to_string()),
                        warnings: warnings.map_err(|e| e.to_string()),
                        observations: observations.map_err(|e| e.to_string()),
                        cities: cities.map_err(|e| e.to_string()),
                    },
                    location,
                }
            });
            let _ = tx.send(loaded);
        });
    }

    fn receive(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(loaded) => {
                let errors = feed_errors(&loaded.data);
                self.status = "Feeds updated".into();
                if let Some(location) = loaded.location {
                    // A manual selection made while loading must not be overwritten.
                    if self.place == Place::National && !self.searching {
                        match location.and_then(|location| locate(&loaded.data, location)) {
                            Ok((place, status)) => {
                                self.place = place;
                                self.status = status;
                            }
                            Err(error) => {
                                self.status =
                                    format!("Location unavailable: {error}. Showing Estonia.")
                            }
                        }
                    }
                }
                if !errors.is_empty() {
                    self.status = format!("{}  |  {}", self.status, errors.join("  |  "));
                }
                self.data = Some(loaded.data);
                self.pending = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.status = "Weather worker stopped unexpectedly; press r to retry".into();
                self.pending = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn results(&self) -> Vec<Place> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let query = self.query.to_lowercase();
        let mut places = BTreeSet::new();
        if let Ok(forecast) = &data.forecast {
            for period in forecast
                .forecasts
                .iter()
                .flat_map(|f| [f.day.as_ref(), f.night.as_ref()])
                .flatten()
            {
                places.extend(period.places.iter().map(|p| p.name.clone()));
            }
        }
        let mut results: Vec<_> = places
            .into_iter()
            .filter(|name| name.to_lowercase().contains(&query))
            .map(Place::Forecast)
            .collect();
        if let Ok(cities) = &data.cities {
            results.extend(
                cities
                    .stations
                    .iter()
                    .filter(|city| {
                        city.name_eng.to_lowercase().contains(&query)
                            || city.name_est.to_lowercase().contains(&query)
                    })
                    .map(|city| Place::City(city.name_eng.clone())),
            );
        }
        if "estonia".contains(&query) {
            results.insert(0, Place::National);
        }
        results
    }
}

fn feed_errors(data: &Data) -> Vec<String> {
    let mut errors = Vec::new();
    for (name, error) in [
        ("Forecast", data.forecast.as_ref().err()),
        ("Warnings", data.warnings.as_ref().err()),
        ("Observations", data.observations.as_ref().err()),
        ("European cities", data.cities.as_ref().err()),
    ] {
        if let Some(error) = error {
            errors.push(format!("{name}: {error}"));
        }
    }
    errors
}

// Names are matched as whole words, so Harku matches Tallinn-Harku but not
// an unrelated station whose name merely contains the same letters.
fn station_matches(station: &str, place: &str) -> bool {
    let station = station.to_lowercase();
    let place = place.to_lowercase();
    station == place
        || station
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part == place)
}

fn distance_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    6371.0 * 2.0 * a.clamp(0.0, 1.0).sqrt().asin()
}

fn locate(data: &Data, location: Location) -> Result<(Place, String), String> {
    if !location.success {
        return Err(location
            .message
            .unwrap_or_else(|| "IP lookup failed".into()));
    }
    let city = location
        .city
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("your area");
    if location.country_code.as_deref() == Some("EE") {
        let (lat, lon) = location
            .latitude
            .zip(location.longitude)
            .filter(|(lat, lon)| {
                lat.is_finite()
                    && lon.is_finite()
                    && (-90.0..=90.0).contains(lat)
                    && (-180.0..=180.0).contains(lon)
            })
            .ok_or("IP lookup returned no valid coordinates")?;
        let forecast = data
            .forecast
            .as_ref()
            .map_err(|e| format!("forecast unavailable: {e}"))?;
        let observations = data
            .observations
            .as_ref()
            .map_err(|e| format!("stations unavailable: {e}"))?;
        let mut closest: Option<(&str, f64)> = None;
        for place in forecast
            .forecasts
            .iter()
            .flat_map(|f| [f.day.as_ref(), f.night.as_ref()])
            .flatten()
            .flat_map(|p| &p.places)
        {
            for station in observations
                .stations
                .iter()
                .filter(|s| station_matches(&s.name, &place.name))
            {
                if let Some((slat, slon)) = station.latitude.zip(station.longitude) {
                    let distance = distance_km(lat, lon, slat, slon);
                    if distance.is_finite() && closest.is_none_or(|(_, best)| distance < best) {
                        closest = Some((&place.name, distance));
                    }
                }
            }
        }
        let (name, distance) = closest.ok_or("no forecast place matched a station")?;
        Ok((
            Place::Forecast(name.into()),
            format!(
                "Approximate IP location: {city}; nearest forecast station {distance:.0} km away"
            ),
        ))
    } else {
        let cities = data
            .cities
            .as_ref()
            .map_err(|e| format!("cities unavailable: {e}"))?;
        let found = cities
            .stations
            .iter()
            .find(|c| {
                c.name_eng.eq_ignore_ascii_case(city) || c.name_est.eq_ignore_ascii_case(city)
            })
            .ok_or_else(|| format!("no European city observation for {city}"))?;
        Ok((
            Place::City(found.name_eng.clone()),
            format!("Approximate IP location: {city}; European observation"),
        ))
    }
}

fn matching_station<'a>(data: &'a Data, place: &Place) -> Option<&'a Station> {
    let Place::Forecast(name) = place else {
        return None;
    };
    data.observations
        .as_ref()
        .ok()?
        .stations
        .iter()
        .find(|station| station_matches(&station.name, name))
}

fn temperature(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.0}°"))
}

fn range(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(a), Some(b)) => format!("{a:.0}° / {b:.0}°"),
        (Some(a), None) => format!("low {a:.0}°"),
        (None, Some(b)) => format!("high {b:.0}°"),
        _ => "—".into(),
    }
}

fn period_line(date: &str, label: &str, period: &ForecastPeriod, place: &Place) -> Line<'static> {
    let local = match place {
        Place::Forecast(name) => period
            .places
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name)),
        _ => None,
    };
    let (scope, phenomenon, temp) = if let Some(local) = local {
        (
            "LOCAL",
            local.phenomenon.as_deref().unwrap_or("Not reported"),
            range(local.temperature_min, local.temperature_max),
        )
    } else {
        (
            "ESTONIA",
            period.phenomenon.as_deref().unwrap_or("Not reported"),
            range(period.temperature_min, period.temperature_max),
        )
    };
    Line::from(vec![
        Span::styled(
            format!("{date}  {label:<5} "),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!("{scope:<7} "),
            Style::default().fg(if local.is_some() {
                Color::Green
            } else {
                Color::DarkGray
            }),
        ),
        Span::styled(format!("{temp:<15}"), Style::default().fg(Color::Yellow)),
        Span::raw(phenomenon.to_owned()),
    ])
}

fn weather_art(phenomenon: &str) -> (&'static [&'static str], Color) {
    let p = phenomenon.to_lowercase();
    if p.contains("snow") || p.contains("sleet") {
        (
            &[
                "       .--.      ",
                "    .-(    ).    ",
                "   (___.__)__)   ",
                "    *  *  *  *   ",
                "      *  *  *    ",
            ],
            Color::LightCyan,
        )
    } else if p.contains("rain") || p.contains("shower") {
        (
            &[
                "       .--.      ",
                "    .-(    ).    ",
                "   (___.__)__)   ",
                "    /  /  /  /   ",
                "   /  /  /  /    ",
            ],
            Color::LightBlue,
        )
    } else if p.contains("cloud") || p.contains("overcast") || p.contains("fog") {
        (
            &[
                "       .--.      ",
                "    .-(    ).    ",
                "   (___.__)__)   ",
                "      ~  ~       ",
                "   ~       ~     ",
            ],
            Color::Gray,
        )
    } else {
        (
            &[
                "      \\  |  /     ",
                "    `.  ☀  .'    ",
                "   —  ☀☀☀  —    ",
                "    .'  ☀  `.    ",
                "      /  |  \\     ",
            ],
            Color::Yellow,
        )
    }
}

fn panel(title: &str, color: Color) -> Block<'_> {
    Block::default()
        .title(format!(" {title} "))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(color))
}

fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(Color::Rgb(12, 19, 34)).fg(Color::White)),
        area,
    );
    if area.width < 42 || area.height < 14 {
        frame.render_widget(
            Paragraph::new("vihmahoog  •  Enlarge terminal (42 × 14)\nq quit")
                .style(Style::default().fg(Color::Yellow)),
            area,
        );
        return;
    }
    if area.height < 24 || (area.width < 90 && area.height < 28) {
        draw_compact(frame, area, app);
        if app.searching {
            draw_search(frame, area, app);
        } else if app.warning_view {
            draw_warnings(frame, area, app);
        }
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(3),
            Constraint::Length(2),
        ])
        .split(area);
    let header = Line::from(vec![
        Span::styled(
            "  VIHMAHOOG  ",
            Style::default()
                .fg(Color::Rgb(255, 207, 72))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  /  WEATHER AT A GLANCE", Style::default().fg(Color::Cyan)),
    ]);
    frame.render_widget(
        Paragraph::new(header).block(panel("☀  ESTONIAN WEATHER", Color::Blue)),
        chunks[0],
    );
    let body = if area.width >= 90 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
            .split(chunks[1])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(12), Constraint::Min(3)])
            .split(chunks[1])
    };
    draw_now(frame, body[0], app);
    draw_forecast(frame, body[1], app);
    let warning = match &app.data {
        None => "Loading warnings...".to_owned(),
        Some(data) => match &data.warnings {
            Err(e) => format!("Warnings unavailable: {e}"),
            Ok(warnings) if warnings.warnings.is_empty() => "No active warnings published".into(),
            Ok(warnings) => warnings
                .warnings
                .iter()
                .map(|w| {
                    format!(
                        "{}: {}",
                        w.area_eng
                            .as_deref()
                            .or(w.area_est.as_deref())
                            .unwrap_or("Area not specified"),
                        w.content_eng
                            .as_deref()
                            .or(w.content_est.as_deref())
                            .unwrap_or("No warning text")
                    )
                })
                .collect::<Vec<_>>()
                .join("  •  "),
        },
    };
    frame.render_widget(
        Paragraph::new(warning)
            .style(Style::default().fg(Color::LightYellow))
            .block(panel("⚠  WARNINGS", Color::Rgb(238, 145, 58))),
        chunks[2],
    );
    let footer = vec![
        Line::styled(app.status.clone(), Style::default().fg(Color::Gray)),
        Line::from(vec![
            Span::styled(" / ", Style::default().fg(Color::Yellow)),
            Span::raw("search  "),
            Span::styled("r", Style::default().fg(Color::Yellow)),
            Span::raw(" refresh  "),
            Span::styled("w", Style::default().fg(Color::Yellow)),
            Span::raw(" warnings  "),
            Span::styled("↑↓", Style::default().fg(Color::Yellow)),
            Span::raw(" scroll  "),
            Span::styled("q", Style::default().fg(Color::Yellow)),
            Span::raw(" quit  •  Estonian Environment Agency · ilmateenistus.ee"),
        ]),
    ];
    frame.render_widget(Paragraph::new(footer), chunks[3]);
    if app.searching {
        draw_search(frame, area, app);
    } else if app.warning_view {
        draw_warnings(frame, area, app);
    }
}

fn draw_compact(frame: &mut Frame, area: Rect, app: &App) {
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(2),
            Constraint::Length(2),
        ])
        .split(area);
    let observation = app
        .data
        .as_ref()
        .map(|data| match &app.place {
            Place::Forecast(_) => matching_station(data, &app.place)
                .map(|s| {
                    format!(
                        "{} · {} · wind {}",
                        s.name,
                        temperature(s.airtemperature),
                        s.windspeed.map_or("—".into(), |v| format!("{v:.1} m/s"))
                    )
                })
                .unwrap_or_else(|| "No matching station observation".into()),
            Place::City(name) => data
                .cities
                .as_ref()
                .ok()
                .and_then(|c| c.stations.iter().find(|c| &c.name_eng == name))
                .map(|c| {
                    format!(
                        "European observation · {} · {}",
                        c.name_eng,
                        temperature(c.temperature)
                    )
                })
                .unwrap_or_else(|| "City observation unavailable".into()),
            Place::National => "Estonian national forecast".into(),
        })
        .unwrap_or_else(|| "Loading weather...".into());
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(
                format!(" ☀ VIHMAHOOG  ·  {}", app.place.label()),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::styled(format!(" {observation}"), Style::default().fg(Color::Cyan)),
        ]),
        parts[0],
    );
    draw_forecast(frame, parts[1], app);
    let warning = match &app.data {
        None => "Loading warnings".to_string(),
        Some(data) => match &data.warnings {
            Ok(warnings) if warnings.warnings.is_empty() => "No active warnings".to_string(),
            Ok(warnings) => format!(
                "⚠ {} warning(s) · {}",
                warnings.warnings.len(),
                warnings.warnings[0]
                    .content_eng
                    .as_deref()
                    .or(warnings.warnings[0].content_est.as_deref())
                    .unwrap_or("No warning text")
            ),
            Err(error) => format!("Warnings unavailable: {error}"),
        },
    };
    frame.render_widget(
        Paragraph::new(warning)
            .style(Style::default().fg(Color::LightYellow))
            .wrap(Wrap { trim: true }),
        parts[2],
    );
    frame.render_widget(Paragraph::new(vec![
        Line::raw(app.status.clone()),
        Line::styled("/ search · w warnings · ↑↓ scroll · r refresh · q quit · Estonian Environment Agency · ilmateenistus.ee", Style::default().fg(Color::Cyan)),
    ]), parts[3]);
}

fn draw_now(frame: &mut Frame, area: Rect, app: &App) {
    let mut lines = vec![Line::styled(
        format!("  {}", app.place.label()),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )];
    let mut phenomenon = "Unknown";
    let mut reading = "—".to_owned();
    let mut details = Vec::new();
    if let Some(data) = &app.data {
        match &app.place {
            Place::City(name) => {
                if let Some(city) = data
                    .cities
                    .as_ref()
                    .ok()
                    .and_then(|c| c.stations.iter().find(|c| &c.name_eng == name))
                {
                    reading = temperature(city.temperature);
                    details.push(format!("European observation · {}", city.name_eng));
                    details.push(format!(
                        "Wind {}   Humidity {}",
                        city.wind.map_or("—".into(), |v| format!("{v:.1} m/s")),
                        city.relativehumidity
                            .map_or("—".into(), |v| format!("{v:.0}%"))
                    ));
                    details.push("Local forecast not provided by this feed".into());
                } else if let Err(error) = &data.cities {
                    details.push(format!("European observations unavailable: {error}"));
                } else {
                    details.push("City observation no longer available".into());
                }
            }
            _ => {
                if let Some(station) = matching_station(data, &app.place) {
                    phenomenon = station.phenomenon.as_deref().unwrap_or("Unknown");
                    reading = temperature(station.airtemperature);
                    details.push(format!("Observation · {}", station.name));
                    details.push(format!(
                        "Wind {}   Humidity {}",
                        station
                            .windspeed
                            .map_or("—".into(), |v| format!("{v:.1} m/s")),
                        station
                            .relativehumidity
                            .map_or("—".into(), |v| format!("{v:.0}%"))
                    ));
                    details.push(format!(
                        "Rain {}   Pressure {}",
                        station
                            .precipitations
                            .map_or("—".into(), |v| format!("{v:.1} mm")),
                        station
                            .airpressure
                            .map_or("—".into(), |v| format!("{v:.0} hPa"))
                    ));
                } else {
                    details.push(match &data.observations {
                        Err(error) => format!("Observations unavailable: {error}"),
                        Ok(_) => "No matching station observation".into(),
                    });
                }
                if phenomenon == "Unknown" {
                    if let Ok(forecasts) = &data.forecast {
                        if let Some(period) = forecasts
                            .forecasts
                            .first()
                            .and_then(|f| f.day.as_ref().or(f.night.as_ref()))
                        {
                            phenomenon = match &app.place {
                                Place::Forecast(name) => period
                                    .places
                                    .iter()
                                    .find(|p| &p.name == name)
                                    .and_then(|p| p.phenomenon.as_deref())
                                    .unwrap_or("Unknown"),
                                _ => period.phenomenon.as_deref().unwrap_or("Unknown"),
                            };
                            if phenomenon != "Unknown" {
                                details.push("Illustration: forecast, not an observation".into());
                            }
                        }
                    }
                }
            }
        }
    }
    let (art, color) = if phenomenon == "Unknown" {
        (
            &[
                "       .--.      ",
                "    .-( ?  ).    ",
                "   (___.__)__)   ",
                "                 ",
                "                 ",
            ][..],
            Color::DarkGray,
        )
    } else {
        weather_art(phenomenon)
    };
    for row in art {
        lines.push(Line::styled(
            format!("  {row}"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
    }
    lines.push(Line::from(vec![
        Span::styled(
            format!("  {reading}  "),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(phenomenon.to_owned(), Style::default().fg(Color::LightCyan)),
    ]));
    lines.extend(
        details
            .into_iter()
            .map(|text| Line::styled(format!("  {text}"), Style::default().fg(Color::Gray))),
    );
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel("NOW", Color::Cyan))
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_forecast(frame: &mut Frame, area: Rect, app: &App) {
    let mut lines = Vec::new();
    match &app.data {
        None => lines.push(Line::raw("Loading forecast...")),
        Some(data) => match &data.forecast {
            Err(error) => lines.push(Line::raw(format!("Forecast unavailable: {error}"))),
            Ok(forecasts) => {
                if matches!(app.place, Place::City(_)) {
                    lines.push(Line::styled(
                        "European cities: observations only",
                        Style::default().fg(Color::Yellow),
                    ));
                    lines.push(Line::raw("Estonian national forecast:"));
                }
                for forecast in &forecasts.forecasts {
                    let date = forecast.date.to_string();
                    if let Some(night) = &forecast.night {
                        lines.push(period_line(&date, "NIGHT", night, &app.place));
                    }
                    if let Some(day) = &forecast.day {
                        lines.push(period_line(&date, "DAY", day, &app.place));
                    }
                }
                if lines.is_empty() {
                    lines.push(Line::raw("No forecast periods published"));
                }
                if let Some(period) = forecasts
                    .forecasts
                    .first()
                    .and_then(|f| f.day.as_ref().or(f.night.as_ref()))
                {
                    if let Some(text) = &period.text {
                        lines.push(Line::raw(""));
                        lines.push(Line::styled(
                            "ESTONIA · FORECAST DISCUSSION",
                            Style::default().fg(Color::Magenta),
                        ));
                        lines.push(Line::raw(text.clone()));
                    }
                }
            }
        },
    }
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel("FORECAST  ·  DAY / NIGHT", Color::Magenta))
            .wrap(Wrap { trim: true })
            .scroll((app.scroll, 0)),
        area,
    );
}

fn draw_warnings(frame: &mut Frame, area: Rect, app: &App) {
    let popup = Rect::new(
        2,
        2,
        area.width.saturating_sub(4),
        area.height.saturating_sub(4),
    );
    let mut lines = Vec::new();
    match app.data.as_ref().map(|data| &data.warnings) {
        None => lines.push(Line::raw("Loading warnings...")),
        Some(Err(error)) => lines.push(Line::raw(format!("Warnings unavailable: {error}"))),
        Some(Ok(warnings)) if warnings.warnings.is_empty() => {
            lines.push(Line::raw("No active warnings published"))
        }
        Some(Ok(warnings)) => {
            for warning in &warnings.warnings {
                lines.push(Line::styled(
                    warning
                        .area_eng
                        .as_deref()
                        .or(warning.area_est.as_deref())
                        .unwrap_or("Area not specified")
                        .to_owned(),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ));
                lines.push(Line::raw(
                    warning
                        .content_eng
                        .as_deref()
                        .or(warning.content_est.as_deref())
                        .unwrap_or("No warning text")
                        .to_owned(),
                ));
                lines.push(Line::raw(""));
            }
        }
    }
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel(
                "WARNINGS · ↑↓ scroll · Esc close",
                Color::Rgb(238, 145, 58),
            ))
            .wrap(Wrap { trim: true })
            .scroll((app.warning_scroll, 0)),
        popup,
    );
}

fn draw_search(frame: &mut Frame, area: Rect, app: &App) {
    let width = area.width.saturating_sub(4).min(70);
    let height = area.height.saturating_sub(4).min(16);
    let popup = Rect::new(
        (area.width - width) / 2,
        (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(popup);
    frame.render_widget(
        Paragraph::new(format!(" {}_", app.query))
            .block(panel("SEARCH · type a place", Color::Yellow)),
        parts[0],
    );
    let results = app.results();
    let visible = parts[1].height.saturating_sub(2) as usize;
    let start = app.selected.saturating_add(1).saturating_sub(visible);
    let items: Vec<_> = results
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(index, place)| {
            let kind = match place {
                Place::National => "national forecast",
                Place::Forecast(_) => "forecast place",
                Place::City(_) => "European observation",
            };
            let style = if index == app.selected {
                Style::default().fg(Color::Black).bg(Color::Yellow)
            } else {
                Style::default().fg(Color::White)
            };
            ListItem::new(format!("  {:<25} {kind}", place.label())).style(style)
        })
        .collect();
    let title = if results.is_empty() {
        " No matches · Esc to close "
    } else {
        " ↑↓ select · Enter open · Esc cancel "
    };
    frame.render_widget(List::new(items).block(panel(title, Color::Blue)), parts[1]);
}

fn run(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, mut app: App) -> io::Result<()> {
    loop {
        app.receive();
        terminal.draw(|frame| draw(frame, &app))?;
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press && key.kind != KeyEventKind::Repeat {
                continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                break;
            }
            if app.warning_view {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('w') => app.warning_view = false,
                    KeyCode::Down => app.warning_scroll = app.warning_scroll.saturating_add(1),
                    KeyCode::Up => app.warning_scroll = app.warning_scroll.saturating_sub(1),
                    _ => {}
                }
            } else if app.searching {
                match key.code {
                    KeyCode::Esc => app.searching = false,
                    KeyCode::Char(c) => {
                        app.query.push(c);
                        app.selected = 0;
                    }
                    KeyCode::Backspace => {
                        app.query.pop();
                        app.selected = 0;
                    }
                    KeyCode::Down => {
                        app.selected =
                            (app.selected + 1).min(app.results().len().saturating_sub(1));
                    }
                    KeyCode::Up => app.selected = app.selected.saturating_sub(1),
                    KeyCode::Enter => {
                        if let Some(place) = app.results().get(app.selected) {
                            app.place = place.clone();
                            app.scroll = 0;
                            app.status = "Selected from published feed places".into();
                            app.searching = false;
                        }
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('/') => {
                        app.searching = true;
                        app.query.clear();
                        app.selected = 0;
                    }
                    KeyCode::Char('r') => app.refresh(false),
                    KeyCode::Char('w') => {
                        app.warning_view = true;
                        app.warning_scroll = 0;
                    }
                    KeyCode::Down => app.scroll = app.scroll.saturating_add(1),
                    KeyCode::Up => app.scroll = app.scroll.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut no_location = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--no-location" => no_location = true,
            "--help" | "-h" => {
                println!("Usage: cargo run --example weather -- [--no-location]\n\nBy default, startup uses ipwho.is to estimate your location from your IP address.");
                return Ok(());
            }
            _ => return Err(format!("Unknown argument: {arg}").into()),
        }
    }
    enable_raw_mode()?;
    if let Err(error) = execute!(stdout(), EnterAlternateScreen) {
        disable_raw_mode()?;
        return Err(error.into());
    }
    let result = (|| {
        let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        run(&mut terminal, App::new(no_location))
    })();
    let raw_result = disable_raw_mode();
    let screen_result = execute!(stdout(), LeaveAlternateScreen);
    result?;
    raw_result?;
    screen_result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn data() -> Data {
        Data {
            forecast: Ok(quick_xml::de::from_str(r#"<forecasts><forecast date="2026-02-01">
                <day><phenomenon>Rain</phenomenon><tempmax>8</tempmax>
                <place><name>Harku</name><phenomenon>Sunny</phenomenon><tempmax>9</tempmax></place>
                <place><name>Tartu</name><tempmax>5</tempmax></place></day>
                <night><phenomenon>Snow</phenomenon><tempmin>-2</tempmin></night>
                </forecast></forecasts>"#).unwrap()),
            observations: Ok(quick_xml::de::from_str(r#"<observations timestamp="1">
                <station><name>Tallinn-Harku</name><latitude>59.4</latitude><longitude>24.6</longitude><airtemperature>3</airtemperature></station>
                <station><name>Tartu</name><latitude>58.4</latitude><longitude>26.7</longitude></station>
                </observations>"#).unwrap()),
            cities: Ok(quick_xml::de::from_str(r#"<weather timestamp_gmt="1">
                <station><name_est>London</name_est><name_eng>London</name_eng><temperature>10</temperature></station>
                </weather>"#).unwrap()),
            warnings: Ok(quick_xml::de::from_str("<warnings/>").unwrap()),
        }
    }

    fn location(country: &str, city: &str, lat: f64, lon: f64) -> Location {
        Location {
            success: true,
            city: Some(city.into()),
            country_code: Some(country.into()),
            latitude: Some(lat),
            longitude: Some(lon),
            message: None,
        }
    }

    fn test_app() -> App {
        App {
            data: Some(data()),
            place: Place::Forecast("Harku".into()),
            status: "Ready".into(),
            searching: false,
            warning_view: false,
            warning_scroll: 0,
            query: String::new(),
            selected: 0,
            scroll: 0,
            pending: None,
            no_location: true,
        }
    }

    #[test]
    fn station_matching_uses_words_not_substrings() {
        assert!(station_matches("Tallinn-Harku", "Harku"));
        assert!(station_matches("Kuressaare linn", "Kuressaare"));
        assert!(!station_matches("Harkujärve", "Harku"));
    }

    #[test]
    fn distance_and_weather_types() {
        assert!(distance_km(59.4, 24.7, 59.4, 24.7) < 0.001);
        assert!(distance_km(59.4, 24.7, 58.4, 26.7) > 100.0);
        assert_eq!(weather_art("Light rain").1, Color::LightBlue);
        assert_eq!(weather_art("Snow").1, Color::LightCyan);
        assert_eq!(weather_art("Sunny").1, Color::Yellow);
    }

    #[test]
    fn location_selects_nearest_forecast_or_european_observation() {
        assert_eq!(
            locate(&data(), location("EE", "Tallinn", 59.4, 24.7))
                .unwrap()
                .0,
            Place::Forecast("Harku".into())
        );
        assert_eq!(
            locate(&data(), location("GB", "London", 51.5, -0.1))
                .unwrap()
                .0,
            Place::City("London".into())
        );
        assert!(locate(&data(), location("GB", "Unknown", 51.5, -0.1)).is_err());
        assert!(locate(&data(), location("EE", "Tallinn", f64::NAN, 24.7)).is_err());
    }

    #[test]
    fn search_and_forecast_fallback_are_explicit() {
        let mut app = test_app();
        app.query = "lon".into();
        assert_eq!(app.results(), vec![Place::City("London".into())]);
        app.query = "hark".into();
        assert_eq!(app.results(), vec![Place::Forecast("Harku".into())]);
        let forecasts = app.data.as_ref().unwrap().forecast.as_ref().unwrap();
        let f = &forecasts.forecasts[0];
        let local = period_line("date", "DAY", f.day.as_ref().unwrap(), &app.place).to_string();
        let fallback =
            period_line("date", "NIGHT", f.night.as_ref().unwrap(), &app.place).to_string();
        assert!(local.contains("LOCAL") && local.contains("Sunny") && local.contains("9°"));
        assert!(fallback.contains("ESTONIA") && fallback.contains("Snow"));
    }

    #[test]
    fn dashboard_renders_at_multiple_terminal_sizes() {
        let mut app = test_app();
        for (width, height) in [(120, 35), (70, 28), (50, 16), (20, 8)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| draw(f, &app)).unwrap();
            app.searching = true;
            terminal.draw(|f| draw(f, &app)).unwrap();
            app.searching = false;
        }
    }
}
