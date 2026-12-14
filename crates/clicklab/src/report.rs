//! Results: a Markdown summary for people and JSON for tools.

use myclicker_core::stats::{Summary, fmt_ms};
use serde_json::{Value, json};

/// One test or measurement.
pub struct Section {
    pub name: String,
    pub passed: Option<bool>,
    pub lines: Vec<String>,
    pub data: Value,
}

impl Section {
    pub fn new(name: impl Into<String>) -> Section {
        Section { name: name.into(), passed: None, lines: Vec::new(), data: json!({}) }
    }

    pub fn line(&mut self, s: impl Into<String>) {
        self.lines.push(s.into());
    }

    /// Records a check; a section passes only if all its checks pass.
    pub fn check(&mut self, ok: bool, what: impl Into<String>) {
        let what = what.into();
        self.lines.push(format!("{} {what}", if ok { "PASS" } else { "FAIL" }));
        self.passed = Some(self.passed.unwrap_or(true) && ok);
    }

    pub fn set(&mut self, key: &str, v: Value) {
        if let Value::Object(m) = &mut self.data {
            m.insert(key.to_string(), v);
        }
    }
}

pub fn summary_json(s: &Summary) -> Value {
    json!({
        "count": s.count,
        "min_ns": s.min_ns,
        "p50_ns": s.p50_ns,
        "p95_ns": s.p95_ns,
        "p99_ns": s.p99_ns,
        "max_ns": s.max_ns,
        "mean_ns": s.mean_ns,
    })
}

pub fn summary_line(label: &str, s: &Summary) -> String {
    format!(
        "{label}: n={} median {} · p95 {} · p99 {} · max {}",
        s.count,
        fmt_ms(s.p50_ns),
        fmt_ms(s.p95_ns),
        fmt_ms(s.p99_ns),
        fmt_ms(s.max_ns)
    )
}

pub fn markdown(title: &str, env: &[(String, String)], sections: &[Section]) -> String {
    let mut out = format!("# {title}\n\n");
    for (k, v) in env {
        out.push_str(&format!("- {k}: {v}\n"));
    }
    out.push('\n');
    for s in sections {
        let status = match s.passed {
            Some(true) => " (pass)",
            Some(false) => " (FAIL)",
            None => "",
        };
        out.push_str(&format!("## {}{status}\n\n", s.name));
        for l in &s.lines {
            out.push_str(&format!("- {l}\n"));
        }
        out.push('\n');
    }
    out
}

pub fn to_json(env: &[(String, String)], sections: &[Section]) -> Value {
    let env: serde_json::Map<String, Value> = env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    json!({
        "environment": env,
        "sections": sections.iter().map(|s| json!({
            "name": s.name,
            "passed": s.passed,
            "notes": s.lines,
            "data": s.data,
        })).collect::<Vec<_>>(),
    })
}
