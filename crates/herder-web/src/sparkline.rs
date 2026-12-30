//! A share over the last ten minutes as a bare line, as Activity Monitor draws CPU history: a
//! 1.25 px polyline with round caps and joins, without fill, axes, dots, frame or background,
//! on a fixed 0–100% scale so noise never reads as a spike. A gap of over a minute breaks it
//! (`workload::polylines`). It takes the secondary text colour, or the warning colour while its
//! share is a warning (machine.css).

use leptos::prelude::*;

use crate::workload::{self, Sample};

/// The line of `value` over `samples`, `width` by `height` px; `width` 0 fills its container.
/// `label` names it for a screen reader: "CPU over the last 10 minutes, now 34%".
#[component]
pub fn Sparkline(
    samples: Vec<Sample>,
    value: fn(&Sample) -> f64,
    width: u32,
    height: u32,
    label: String,
) -> impl IntoView {
    // A line that fills its container is drawn in a wide box, stretched to fit: the stroke
    // keeps its width.
    let box_width = if width == 0 { 600 } else { width };
    let lines = workload::polylines(&samples, value, f64::from(box_width), f64::from(height))
        .into_iter()
        .map(|points| view! { <polyline points=points></polyline> })
        .collect_view();
    view! {
        <svg
            class="sparkline"
            role="img"
            aria-label=label
            width=(width > 0).then(|| width.to_string())
            height=height.to_string()
            viewBox=format!("0 0 {box_width} {height}")
            preserveAspectRatio="none"
        >
            {lines}
        </svg>
    }
}
