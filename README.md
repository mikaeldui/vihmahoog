# vihmahoog

A strongly typed asynchronous Rust client for the Estonian Environment Agency
Weather Services' XML feeds.

```toml
[dependencies]
vihmahoog = "0"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust,no_run
use vihmahoog::Client;

#[tokio::main]
async fn main() -> Result<(), vihmahoog::Error> {
    let client = Client::new();
    let observations = client.observations().await?;
    for station in observations.stations {
        println!("{}: {:?} °C", station.name, station.airtemperature);
    }
    let forecast = client.forecast().await?;
    let warnings = client.warnings().await?;
    let cities = client.european_cities().await?;
    Ok(())
}
```

Missing measurements are represented by `Option`, not zero. Timestamps are
Unix seconds, forecast dates use `chrono::NaiveDate`, and European city
weather codes and visibility descriptions are retained as published. The
client reports HTTP, XML, and unexpected-root errors; `Client::with_http_client`
accepts a configured `reqwest::Client` for timeouts and proxies.

The agency requires users of the data to credit the **Estonian Environment
Agency** and link to [ilmateenistus.ee](https://www.ilmateenistus.ee/).
See the [feed documentation](https://www.ilmateenistus.ee/teenused/ilmainfo/?lang=en)
and [station field descriptions](https://www.ilmateenistus.ee/teenused/ilmainfo/eesti-vaatlusandmed-xml/).

## Terminal example

<img width="2112" height="1620" alt="image" src="https://github.com/user-attachments/assets/c470b822-0474-4290-bb05-98774a460f26" />

Run `cargo run --example weather` in a Unicode- and colour-capable terminal
(Rust 1.88 or newer is required for this example). It loads the forecast,
warnings, Estonian observations and European city observations concurrently.
Press `/` to search the places published in those feeds, use the arrow keys
and Enter to select one, `w` to read warnings, `r` to refresh, and `q` to quit.
Use the up/down arrows to scroll the forecast or warnings. Search is local to
the downloaded feeds, not a general-purpose geocoder.

On startup the example asks **ipwho.is** for an approximate IP-based location;
that service receives your IP address. This is not GPS and can be inaccurate,
especially with a VPN. Pass `--no-location` to skip this request and start with
the national forecast instead. In Estonia the app selects the closest forecast
place that can be matched to an observation station; elsewhere it tries the
reported European city. If location fails or has no match, it displays the
Estonian national forecast. European cities have observations only, not local
forecasts. Later dates may contain only national forecasts; the app labels
these accordingly rather than presenting them as local predictions.

Run `cargo test` for offline tests or `cargo test -- --ignored` to check the
live feeds. A successful push to the default branch publishes version
`0.<run number>.<run attempt>` using the repository's `CARGO_REGISTRY_TOKEN`
secret.
