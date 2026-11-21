//! A new state from the source pane: its command (a herdr action), its one item to open, or the choice list when
//! several files match.
use crate::base::model::ViewState;
use crate::core::{choices, Call, Effect, Viewer};

impl Viewer {
    /// A new state, at `now_ms`: run its command, or show its items. On the viewer's first read (`first`) a command
    /// is skipped: it was meant for an earlier viewer.
    pub fn on_state(&mut self, st: ViewState, first: bool, now_ms: f64) -> Vec<Effect> {
        if let Some(cmd) = st.command.as_deref() {
            if !first {
                return cmd.parse().map_or_else(|_| Vec::new(), |action| self.act(action, now_ms));
            }
        }
        match st.items.len() {
            0 => Vec::new(),
            1 => self.open(st.items[0].clone(), st.mode, None),
            _ => {
                let mut lines = vec!["Several files match. Press a number:".to_string(), String::new()];
                for (n, item) in st.items.iter().take(9).enumerate() {
                    lines.push(format!("{}  {}", n + 1, item.label));
                }
                // the list covers the page and takes its place (`choices::show`): the old file is not followed either
                let (c, items) = (&mut *self, st.items);
                choices::show(items, &mut c.choices, &mut c.doc, &mut c.tiles, &mut c.pointer, &mut c.last, &mut c.sel);
                let mut fx = vec![Effect::Call(Call::Watch(None))];
                fx.extend(self.draw_bar());
                fx.extend(self.message(&lines));
                fx
            }
        }
    }
}
