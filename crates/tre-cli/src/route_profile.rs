use std::cell::Cell;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

#[derive(Clone, Copy)]
pub(super) struct StartupProfile(Option<Instant>);

impl StartupProfile {
    pub(super) fn from_env() -> Self {
        let enabled = std::env::var("TRE_PROFILE_ROUTES").as_deref() == Ok("1");
        Self(enabled.then(Instant::now))
    }

    pub(super) fn enabled(self) -> bool {
        self.0.is_some()
    }

    pub(super) fn mark(self, phase: &str) {
        if let Some(started) = self.0 {
            eprintln!("{}", json!({
                "type": "startup-profile", "phase": phase,
                "elapsed_ms": started.elapsed().as_secs_f64() * 1e3,
            }));
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Timing {
    cpu: Option<Duration>,
    wall: Duration,
}

impl Timing {
    fn plus(self, nested: Self) -> Self {
        let cpu = if nested.wall.is_zero() {
            self.cpu
        } else {
            self.cpu.zip(nested.cpu).map(|(a, b)| a + b)
        };
        Self { cpu, wall: self.wall + nested.wall }
    }

    fn excluding(self, nested: Self) -> Self {
        Self {
            cpu: if nested.wall.is_zero() { self.cpu } else {
                self.cpu.zip(nested.cpu).map(|(all, part)| all.saturating_sub(part))
            },
            wall: self.wall.saturating_sub(nested.wall),
        }
    }

    fn json(self) -> Value {
        json!({"cpu_us": self.cpu.map(|cpu| cpu.as_secs_f64() * 1e6), "wall_ms": self.wall.as_secs_f64() * 1e3})
    }
}

#[derive(Default)]
pub(super) struct RouteProfile {
    pub total: Cell<Timing>,
    pub handler: Cell<Timing>,
    pub loader: Cell<Timing>,
    pub postgres: Cell<Timing>,
    pub render: Cell<Timing>,
    pub gzip_encode: Cell<Timing>,
    pub quickjs: Cell<Timing>,
    pub bridge: Cell<Timing>,
    pub aot_context: Cell<Timing>,
    pub queries: Cell<u32>,
    pub pool_waiting_before: Cell<usize>,
    pub native_projection: Cell<bool>,
    pub native_read: Cell<bool>,
}

impl RouteProfile {
    pub fn log(&self, route: &str, has_query: bool, status: u16, gzip: bool) {
        let loader = self.loader.get();
        let postgres = self.postgres.get();
        eprintln!("{}", json!({
            "type": "route-profile", "route": route, "has_query": has_query, "status": status, "gzip": gzip,
            "total": self.total.get().json(), "loader": loader.json(),
            "loader_outside_postgres": loader.excluding(postgres).json(),
            "postgres": postgres.json(), "render": self.render.get().excluding(self.gzip_encode.get()).json(),
            "quickjs": self.quickjs.get().json(), "bridge": self.bridge.get().json(),
            "aot_context": self.aot_context.get().json(),
            "gzip_encode": self.gzip_encode.get().json(),
            "compression_path": self.total.get().excluding(self.handler.get()).plus(self.gzip_encode.get()).json(),
            "queries": self.queries.get(), "pool_waiting_before": self.pool_waiting_before.get(),
            "native_projection": self.native_projection.get(),
            "native_read": self.native_read.get(),
        }));
    }
}

#[cfg(target_os = "linux")]
fn thread_cpu() -> Option<Duration> {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // CLOCK_THREAD_CPUTIME_ID reports CPU for the current worker thread.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
        return None;
    }
    Some(Duration::new(time.tv_sec.try_into().ok()?, time.tv_nsec.try_into().ok()?))
}

#[cfg(not(target_os = "linux"))]
fn thread_cpu() -> Option<Duration> {
    None
}

pub(super) fn measure_sync<T>(timing: Option<&Cell<Timing>>, call: impl FnOnce() -> T) -> T {
    let Some(timing) = timing else { return call(); };
    let started = Instant::now();
    let before = thread_cpu();
    let result = call();
    let cpu = before.zip(thread_cpu()).map(|(start, end)| end.saturating_sub(start));
    add_timing(timing, cpu, started.elapsed());
    result
}

pub(super) async fn measure<F: Future>(timing: Option<&Cell<Timing>>, future: F) -> F::Output {
    let Some(timing) = timing else { return future.await; };
    let started = Instant::now();
    let mut cpu = Some(Duration::ZERO);
    let mut future = pin!(future);
    let result = poll_fn(|cx| {
        let before = thread_cpu();
        let polled = future.as_mut().poll(cx);
        cpu = cpu.zip(before).zip(thread_cpu()).map(|((sum, start), end)| sum + end.saturating_sub(start));
        polled
    }).await;
    add_timing(timing, cpu, started.elapsed());
    result
}

fn add_timing(timing: &Cell<Timing>, cpu: Option<Duration>, wall: Duration) {
    let previous = timing.get();
    let cpu = if previous.wall.is_zero() {
        cpu
    } else {
        previous.cpu.zip(cpu).map(|(prior, latest)| prior + latest)
    };
    timing.set(Timing { cpu, wall: previous.wall + wall });
}
