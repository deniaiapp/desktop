//! Frame times, with `--features frames`: a line on stderr for every half
//! second in which something moved. Times are in milliseconds.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui_kit::profiler::journal::{ForegroundEvent, ForegroundJournalEntry};
use gpui_kit::profiler::{FrameEvent, FrameTimingCollector, set_trace_enabled};
use gpui_kit::*;

/// A pause this long is not part of a movement.
const STILL: Duration = Duration::from_millis(100);

pub fn watch(cx: &mut App) {
    set_trace_enabled(true);
    let mut events = FrameTimingCollector::new();
    let mut entries = cx.foreground_journal().collector();
    let mut last: Option<Instant> = None;
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let (mut draws, mut presents, mut between) = (vec![], vec![], vec![]);
            let mut phases = [Duration::ZERO; 3];
            for event in events.collect_unseen() {
                match event {
                    FrameEvent::Draw(draw) => {
                        draws.push(draw.draw_duration());
                        phases[0] += draw.phases.request_layout;
                        phases[1] += draw.phases.prepaint;
                        phases[2] += draw.phases.paint;
                    }
                    FrameEvent::Present(present) => {
                        presents.push(present.present_duration());
                        let since = last.replace(present.present_end);
                        between.extend(
                            since
                                .map(|since| present.present_end.duration_since(since))
                                .filter(|time| *time < STILL),
                        );
                    }
                }
            }
            let mut views: BTreeMap<String, Duration> = BTreeMap::new();
            for entry in entries.collect_unseen().entries {
                if let ForegroundJournalEntry::Event(ForegroundEvent::View(view)) = entry {
                    let name = view.name.rsplit("::").next().unwrap_or_default();
                    *views
                        .entry(format!("{name} {}", view.phase.as_str()))
                        .or_default() += view.self_duration;
                }
            }
            if draws.len() < 5 {
                continue;
            }
            let count = draws.len() as f64;
            let [layout, prepaint, paint] = phases.map(|time| time.as_secs_f64() * 1000. / count);
            eprintln!(
                "frames {count:3} | between {} | draw {} (layout {layout:.1} prepaint {prepaint:.1} paint {paint:.1}) | present {}",
                spread(between),
                spread(draws),
                spread(presents),
            );
            let mut views: Vec<_> = views.into_iter().collect();
            views.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
            for (name, time) in views.into_iter().take(6) {
                eprintln!("frames     {:4.1} {name}", time.as_secs_f64() * 1000. / count);
            }
        }
    })
    .detach();
}

/// The median, the 95th percentile and the longest.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort();
    let at = |share: f64| {
        let index = (times.len().saturating_sub(1)) as f64 * share;
        times
            .get(index.round() as usize)
            .map_or(0., |time| time.as_secs_f64() * 1000.)
    };
    format!("{:5.1} {:5.1} {:5.1}", at(0.5), at(0.95), at(1.))
}
