use clap::ArgMatches;
use hop_bar::conf;
use serde_json::json;

use super::cwd;
use crate::cli_out;

pub fn run(m: &ArgMatches) {
    cli_out::check_format(m, "preview");
    let state = m.get_one::<String>("state").map_or("early", String::as_str);
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.trim().parse().ok());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let preset = |p: &str| {
        // names come from the value parser, so the preset exists and parses
        match conf::parse(hop_bar::presets::get(p).unwrap_or_default()) {
            Ok(c) => conf::LoadResult::Ok(c),
            Err(e) => conf::LoadResult::Invalid(e),
        }
    };
    let draw = |state: &str, load: conf::LoadResult| {
        if m.get_flag("subagent") {
            hop_bar::preview::subagent(load, columns, now)
        } else {
            hop_bar::preview::render(state, load, columns, now)
        }
    };
    // (preset, line, header) per rendering: bare `--preset` draws every
    // preset, each under a muted header
    let mut shown: Vec<(Option<&str>, String, String)> = Vec::new();
    match m.get_one::<String>("preset") {
        Some(p) => shown.push((Some(p.as_str()), draw(state, preset(p)), String::new())),
        None if m.value_source("preset").is_some() => {
            for p in hop_bar::presets::NAMES {
                let header = format!("{}\n", hop_bar::style::dim(&format!("── {p} ──")));
                shown.push((Some(p), draw(state, preset(p)), header));
            }
        }
        None => shown.push((
            None,
            draw(state, conf::load(cwd().as_deref())),
            String::new(),
        )),
    }
    let text: String = shown.iter().map(|(_, l, h)| format!("{h}{l}\n")).collect();
    let previews: Vec<_> = shown
        .iter()
        .map(|(p, l, _)| json!({"preset": p, "line": l}))
        .collect();
    let data = json!({"state": state, "subagent": m.get_flag("subagent"), "previews": previews});
    cli_out::emit(m, "preview", &text, &data);
}
