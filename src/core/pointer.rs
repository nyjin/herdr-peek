//! The pointer on the page: mouse reports told apart as gestures, and the scripts about the point under it, waiting to
//! run one at a time.
use crate::base::input::Gestures;
use crate::base::model::SelOp;
use std::collections::VecDeque;

/// A script about the point under the pointer (document CSS px: `geom::page_point` plus the view's top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// The link under a resting pointer, for the status row.
    Hover { x: f64, y: f64 },
    /// The link under a click, to follow.
    Click { x: f64, y: f64 },
    /// The selection script: start, extend or clear the selection, ask for its rectangles or its text.
    Sel(SelOp),
}

pub struct Pointer {
    pub gestures: Gestures,
    /// Pointer scripts waiting to run, first in first out.
    pub jobs: VecDeque<Job>,
}

impl Pointer {
    /// `double_click_ms`: the system's double-click interval.
    pub fn new(double_click_ms: f64) -> Pointer {
        Pointer { gestures: Gestures::new(double_click_ms), jobs: VecDeque::new() }
    }

    /// Queue a script. A newer hover replaces one still waiting, and a drag's newer point one waiting at the back.
    pub fn push(&mut self, j: Job) {
        match j {
            Job::Hover { .. } => self.jobs.retain(|w| !matches!(w, Job::Hover { .. })),
            Job::Sel(SelOp::Extend { .. }) if matches!(self.jobs.back(), Some(Job::Sel(SelOp::Extend { .. }))) => {
                self.jobs.pop_back();
            }
            _ => {}
        }
        self.jobs.push_back(j);
    }

    /// The next script to run.
    pub fn next(&mut self) -> Option<Job> {
        self.jobs.pop_front()
    }

    /// Forget a waiting hover (the bar's tooltips take over from the status row).
    pub fn drop_hover(&mut self) {
        self.jobs.retain(|j| !matches!(j, Job::Hover { .. }));
    }
}
