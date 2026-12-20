//! Framework modules ("providers"). `nakara add` and `nakara remove` edit the lines above the
//! `nakara:*:end` markers. A module initializes after the modules listed
//! before it and after those it names in `depends_on`; commands that start
//! only some modules (`cache:clear`, `session:prune`) also start those.

use nakara::core::Provider;
// nakara:imports:end

/// One entry per line, which `nakara add` and `nakara remove` edit, so
/// rustfmt leaves this function alone.
#[rustfmt::skip]
pub fn all() -> Vec<Box<dyn Provider>> {
    vec![
        // nakara:providers:end
    ]
}
