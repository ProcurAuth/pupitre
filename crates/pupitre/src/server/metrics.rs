// SPDX-License-Identifier: MIT OR Apache-2.0
//! The metrics of 6.28 in the Prometheus text format 0.0.4. A label never holds a subject, an
//! id of a node or a value: the route label is the route pattern.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

/// The upper bounds of the histogram `pupitre_http_request_seconds`.
pub const BUCKETS: [f64; 11] = [0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 10.0];

#[derive(Debug, Default, Clone)]
struct Histogram {
    buckets: [u64; BUCKETS.len()],
    count: u64,
    sum: f64,
}

/// The upper bounds of the histogram `pupitre_plan_seconds` (6.31).
pub const PLAN_BUCKETS: [f64; 12] = [0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0];

#[derive(Debug, Default, Clone)]
struct PlanHistogram {
    buckets: [u64; PLAN_BUCKETS.len()],
    count: u64,
    sum: f64,
}

#[derive(Debug, Default)]
struct Tables {
    http: BTreeMap<(String, u16), u64>,
    seconds: BTreeMap<String, Histogram>,
    store_errors: BTreeMap<String, u64>,
    runs: BTreeMap<(String, String), u64>,
    refused: BTreeMap<String, u64>,
    signatures: BTreeMap<&'static str, u64>,
    plans: BTreeMap<&'static str, u64>,
    plan_seconds: PlanHistogram,
}

/// The counters of the server. The gauges that the store gives (`pupitre_runs_queued` and the
/// others) are read at each scrape and passed to `render`.
#[derive(Debug, Default)]
pub struct Metrics {
    tables: Mutex<Tables>,
}

/// The values that a scrape reads from the process.
#[derive(Debug, Clone, Default)]
pub struct Gauges {
    /// The spans that the queue dropped (6.32).
    pub spans_dropped: u64,
    /// The questions to the PDP that the access layer counted, as `allow`, `deny`, `error` and
    /// the answers that the cache gave (6.31). The access layer is the only source of these four values.
    pub pdp: [u64; 4],
    /// The live runs (`starting` or `running`).
    pub runs_live: u64,
    /// The refused files of the volume.
    pub volume_refused_files: u64,
}

impl Metrics {
    fn tables(&self) -> std::sync::MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Count one request of the main listener.
    pub fn http_request(&self, route: &str, status: u16, elapsed: Duration) {
        let mut t = self.tables();
        *t.http.entry((route.to_string(), status)).or_default() += 1;
        let h = t.seconds.entry(route.to_string()).or_default();
        let secs = elapsed.as_secs_f64();
        for (i, bound) in BUCKETS.iter().enumerate() {
            if secs <= *bound {
                h.buckets[i] += 1;
            }
        }
        h.count += 1;
        h.sum += secs;
    }

    /// Count one failure of a store call (6.31). `method` is the name of the method of the trait.
    pub fn store_error(&self, method: &str) {
        *self.tables().store_errors.entry(method.to_string()).or_default() += 1;
    }

    /// Count one run that reached a status (6.31).
    pub fn run_status(&self, mode: &str, status: &str) {
        *self.tables().runs.entry((mode.to_string(), status.to_string())).or_default() += 1;
    }

    /// Count one run that the server refused with `host_busy` or `runner_busy` (6.31).
    pub fn run_refused(&self, code: &str) {
        *self.tables().refused.entry(code.to_string()).or_default() += 1;
    }

    /// Count one signature of the signer route: `signed` or `refused` (6.31).
    pub fn signature(&self, result: &'static str) {
        *self.tables().signatures.entry(result).or_default() += 1;
    }

    /// Count one plan of the helper: `complete`, `partial` or `failed`, with its time (6.31).
    pub fn plan(&self, status: &'static str, elapsed: Duration) {
        let mut t = self.tables();
        *t.plans.entry(status).or_default() += 1;
        let secs = elapsed.as_secs_f64();
        for (i, bound) in PLAN_BUCKETS.iter().enumerate() {
            if secs <= *bound {
                t.plan_seconds.buckets[i] += 1;
            }
        }
        t.plan_seconds.count += 1;
        t.plan_seconds.sum += secs;
    }

    /// The text of the metrics, with the gauges of this scrape.
    pub fn render(&self, gauges: &Gauges) -> String {
        let t = self.tables();
        let mut out = String::new();
        let family = |out: &mut String, name: &str, kind: &str, help: &str| {
            let _ = writeln!(out, "# HELP {name} {help}");
            let _ = writeln!(out, "# TYPE {name} {kind}");
        };
        family(&mut out, "pupitre_http_requests_total", "counter", "Requests of the main listener.");
        for ((route, status), n) in &t.http {
            let _ = writeln!(out, "pupitre_http_requests_total{{route=\"{}\",status=\"{status}\"}} {n}", escape(route));
        }
        family(&mut out, "pupitre_http_request_seconds", "histogram", "Time of the requests of the main listener.");
        for (route, h) in &t.seconds {
            let route = escape(route);
            for (i, bound) in BUCKETS.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "pupitre_http_request_seconds_bucket{{route=\"{route}\",le=\"{bound}\"}} {}",
                    h.buckets[i]
                );
            }
            let _ = writeln!(out, "pupitre_http_request_seconds_bucket{{route=\"{route}\",le=\"+Inf\"}} {}", h.count);
            let _ = writeln!(out, "pupitre_http_request_seconds_sum{{route=\"{route}\"}} {}", h.sum);
            let _ = writeln!(out, "pupitre_http_request_seconds_count{{route=\"{route}\"}} {}", h.count);
        }
        family(&mut out, "pupitre_pdp_requests_total", "counter", "Questions to the PDP.");
        for result in ["allow", "deny", "error"] {
            let value = match result {
                "allow" => gauges.pdp[0],
                "deny" => gauges.pdp[1],
                _ => gauges.pdp[2],
            };
            let _ = writeln!(out, "pupitre_pdp_requests_total{{result=\"{result}\"}} {value}");
        }
        family(&mut out, "pupitre_pdp_cache_hits_total", "counter", "Answers of the PDP that the cache gave.");
        let _ = writeln!(out, "pupitre_pdp_cache_hits_total {}", gauges.pdp[3]);
        family(&mut out, "pupitre_store_errors_total", "counter", "Failed calls of the store.");
        for (method, n) in &t.store_errors {
            let _ = writeln!(out, "pupitre_store_errors_total{{method=\"{}\"}} {n}", escape(method));
        }
        family(&mut out, "pupitre_runs_total", "counter", "Runs by mode and status.");
        for ((mode, status), n) in &t.runs {
            let _ = writeln!(out, "pupitre_runs_total{{mode=\"{}\",status=\"{}\"}} {n}", escape(mode), escape(status));
        }
        family(&mut out, "pupitre_runs_live", "gauge", "Runs with the status starting or running.");
        let _ = writeln!(out, "pupitre_runs_live {}", gauges.runs_live);
        family(&mut out, "pupitre_runs_refused_total", "counter", "Runs that the server refused.");
        for code in ["host_busy", "runner_busy"] {
            let _ = writeln!(
                out,
                "pupitre_runs_refused_total{{code=\"{code}\"}} {}",
                t.refused.get(code).copied().unwrap_or(0)
            );
        }
        family(&mut out, "pupitre_signatures_total", "counter", "Signatures of the signer route.");
        for result in ["signed", "refused"] {
            let _ = writeln!(
                out,
                "pupitre_signatures_total{{result=\"{result}\"}} {}",
                t.signatures.get(result).copied().unwrap_or(0)
            );
        }
        family(&mut out, "pupitre_volume_refused_files", "gauge", "Refused files of the volume.");
        let _ = writeln!(out, "pupitre_volume_refused_files {}", gauges.volume_refused_files);
        family(&mut out, "pupitre_plans_total", "counter", "Plans that the helper computed.");
        for status in ["complete", "partial", "failed"] {
            let _ = writeln!(
                out,
                "pupitre_plans_total{{status=\"{status}\"}} {}",
                t.plans.get(status).copied().unwrap_or(0)
            );
        }
        family(&mut out, "pupitre_plan_seconds", "histogram", "Time of the plans.");
        for (i, bound) in PLAN_BUCKETS.iter().enumerate() {
            let _ = writeln!(out, "pupitre_plan_seconds_bucket{{le=\"{bound}\"}} {}", t.plan_seconds.buckets[i]);
        }
        let _ = writeln!(out, "pupitre_plan_seconds_bucket{{le=\"+Inf\"}} {}", t.plan_seconds.count);
        let _ = writeln!(out, "pupitre_plan_seconds_sum {}", t.plan_seconds.sum);
        let _ = writeln!(out, "pupitre_plan_seconds_count {}", t.plan_seconds.count);
        family(&mut out, "pupitre_telemetry_spans_dropped_total", "counter", "Spans that the queue dropped.");
        let _ = writeln!(out, "pupitre_telemetry_spans_dropped_total {}", gauges.spans_dropped);
        out
    }
}

/// Escape a label value for the text format.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_has_each_metric_of_6_28() {
        let m = Metrics::default();
        m.http_request("GET /api/session", 200, Duration::from_millis(3));
        m.http_request("GET /api/session", 200, Duration::from_millis(30));
        let g = Gauges { spans_dropped: 2, pdp: [1, 0, 0, 3], ..Gauges::default() };
        let text = m.render(&g);
        for name in [
            "pupitre_http_requests_total",
            "pupitre_http_request_seconds",
            "pupitre_pdp_requests_total",
            "pupitre_pdp_cache_hits_total",
            "pupitre_telemetry_spans_dropped_total",
        ] {
            assert!(text.contains(&format!("# TYPE {name} ")), "{name}");
        }
        assert!(text.contains("pupitre_http_requests_total{route=\"GET /api/session\",status=\"200\"} 2"));
        assert!(text.contains("pupitre_http_request_seconds_bucket{route=\"GET /api/session\",le=\"0.005\"} 1"));
        assert!(text.contains("pupitre_http_request_seconds_bucket{route=\"GET /api/session\",le=\"+Inf\"} 2"));
        assert!(text.contains("pupitre_http_request_seconds_count{route=\"GET /api/session\"} 2"));
        assert!(text.contains("pupitre_pdp_requests_total{result=\"allow\"} 1"));
        assert!(text.contains("pupitre_pdp_requests_total{result=\"deny\"} 0"));
        assert!(text.contains("pupitre_pdp_cache_hits_total 3"));
        assert!(text.contains("pupitre_telemetry_spans_dropped_total 2"));
    }

    #[test]
    fn a_label_value_is_escaped() {
        assert_eq!(escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }
}
