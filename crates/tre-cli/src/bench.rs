use std::{
    collections::BTreeMap,
    future::poll_fn,
    io,
    task::Poll,
    time::{Duration, Instant},
};

use giong::{task::TaskGroup, time::sleep_until};
use giong_http::client::{Client, ErrorKind};
use serde::Serialize;

const USAGE: &str = "Usage: tre bench <http(s)-url> [--rps <1..1000>] [--seconds <1..60>] [--json]";
const MAX_IN_FLIGHT: usize = 128;

struct Options<'a> {
    url: &'a str,
    rate: u32,
    seconds: u32,
    json: bool,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, USAGE)
}

impl<'a> Options<'a> {
    fn parse(args: &'a [String]) -> io::Result<Self> {
        let (url, flags) = args.split_first().ok_or_else(invalid)?;
        let authority = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"))
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .ok_or_else(invalid)?;
        if authority.is_empty() || authority.contains('@') || url.contains(char::is_whitespace) {
            return Err(invalid());
        }
        let mut rate = None;
        let mut seconds = None;
        let mut json = false;
        let mut flags = flags.iter().map(String::as_str);
        while let Some(flag) = flags.next() {
            match flag {
                "--rps" if rate.is_none() => rate = Some(number(flags.next(), 1000)?),
                "--seconds" if seconds.is_none() => seconds = Some(number(flags.next(), 60)?),
                "--json" if !json => json = true,
                _ => return Err(invalid()),
            }
        }
        Ok(Self {
            url,
            rate: rate.unwrap_or(300),
            seconds: seconds.unwrap_or(10),
            json,
        })
    }
}

fn number(value: Option<&str>, max: u32) -> io::Result<u32> {
    value
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1..=max).contains(v))
        .ok_or_else(invalid)
}

#[derive(Default, Serialize)]
struct Report {
    driver: String,
    offered_rps: u32,
    offered: u32,
    successful: usize,
    statuses: BTreeMap<u16, usize>,
    timeouts: usize,
    transport_errors: usize,
    scheduler_drops: usize,
    capacity_drops: usize,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    p99_ms: Option<f64>,
}

enum Outcome {
    Response(u16, Duration),
    Timeout,
    TransportError,
}

impl Report {
    fn record(&mut self, result: Outcome, latencies: &mut Vec<Duration>) {
        match result {
            Outcome::Response(status, elapsed) => {
                *self.statuses.entry(status).or_default() += 1;
                if (200..300).contains(&status) {
                    latencies.push(elapsed);
                }
            }
            Outcome::Timeout => self.timeouts += 1,
            Outcome::TransportError => self.transport_errors += 1,
        }
    }
}

fn percentile(samples: &[Duration], percent: usize) -> Option<f64> {
    let index = (samples.len() * percent).div_ceil(100).checked_sub(1)?;
    Some(samples[index].as_secs_f64() * 1000.0)
}

async fn measure(options: &Options<'_>) -> io::Result<Report> {
    let mut report = Report {
        driver: giong::driver_kind().to_string(),
        offered_rps: options.rate,
        offered: options.rate * options.seconds,
        ..Report::default()
    };
    let client = Client::builder()
        .redirects(0)
        .timeout(Duration::from_secs(3))
        .max_connections_per_host(MAX_IN_FLIGHT)
        .build();
    let mut outstanding = TaskGroup::new();
    let mut latencies = Vec::with_capacity(report.offered as usize);
    let interval = Duration::from_secs(1) / options.rate;
    let max_lag = (interval * 2).max(Duration::from_millis(5));
    let start = Instant::now();
    for index in 0..report.offered {
        let scheduled = start
            + Duration::from_nanos(1_000_000_000 * u64::from(index) / u64::from(options.rate));
        sleep_until(scheduled).await;
        while let Poll::Ready(Some(result)) =
            poll_fn(|cx| Poll::Ready(outstanding.poll_join_next(cx))).await
        {
            report.record(
                result.map_err(|error| io::Error::other(error.to_string()))?,
                &mut latencies,
            );
        }
        if scheduled.elapsed() > max_lag {
            report.scheduler_drops += 1;
        } else if outstanding.len() == MAX_IN_FLIGHT {
            report.capacity_drops += 1;
        } else {
            let request = client
                .get(options.url)
                .header("accept-encoding", "identity");
            outstanding.spawn(async move {
                match request.send().await {
                    Ok(response) => Outcome::Response(response.status(), scheduled.elapsed()),
                    Err(error) if matches!(error.kind(), ErrorKind::Timeout) => Outcome::Timeout,
                    Err(_) => Outcome::TransportError,
                }
            });
        }
    }
    while let Some(result) = outstanding.join_next().await {
        report.record(
            result.map_err(|error| io::Error::other(error.to_string()))?,
            &mut latencies,
        );
    }
    latencies.sort_unstable();
    report.successful = latencies.len();
    report.p50_ms = percentile(&latencies, 50);
    report.p95_ms = percentile(&latencies, 95);
    report.p99_ms = percentile(&latencies, 99);
    Ok(report)
}

pub fn run(args: &[String]) -> io::Result<bool> {
    if matches!(args, [arg] if matches!(arg.as_str(), "-h" | "--help")) {
        println!("{USAGE}");
        return Ok(true);
    }
    let options = Options::parse(args)?;
    let report = giong::Builder::new().block_on(measure(&options))??;
    if options.json {
        println!(
            "{}",
            serde_json::to_string(&report).map_err(io::Error::other)?
        );
    } else {
        let p99 = report
            .p99_ms
            .map_or_else(|| "—".to_owned(), |ms| format!("{ms:.3} ms"));
        println!(
            "{} — {}/{} successful at {} scheduled GET/s, p99 {p99}\nHTTP status counts: {:?}; scheduler drops: {}, capacity drops: {}, timeouts: {}, transport errors: {}",
            report.driver, report.successful, report.offered, report.offered_rps, report.statuses,
            report.scheduler_drops, report.capacity_drops, report.timeouts, report.transport_errors
        );
    }
    Ok(report.successful == report.offered as usize)
}
