//! Which sound output Windows plays on. Soloist opens the default one and
//! stays on it: connect Bluetooth headphones, and it goes on playing into the
//! old ones. It has no option or command to move, so it is started again once
//! another output has taken over, and the song goes on from its place.
use std::time::Duration;

/// How often to look. A look asks Windows for one id and opens nothing.
pub const LOOK: Duration = Duration::from_secs(1);

pub struct Watch {
    /// The default when Soloist started; `None` when there was none.
    opened: Option<String>,
    seen: Option<String>,
}

impl Watch {
    pub fn new(opened: Option<String>) -> Self {
        Self { opened, seen: None }
    }

    /// Whether the default is now an output Soloist did not open. Headphones
    /// may take over and hand back while they connect, so it has to be the
    /// same one twice in a row. With no output at all there is nowhere to go.
    pub fn moved(&mut self, default: Option<String>) -> bool {
        let before = std::mem::replace(&mut self.seen, default);
        self.seen.is_some() && self.seen == before && self.seen != self.opened
    }
}

/// The id of the default output, on Windows.
pub async fn current() -> Option<String> {
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(|| {
            use cpal::traits::{DeviceTrait as _, HostTrait as _};
            let device = cpal::default_host().default_output_device()?;
            Some(device.id().ok()?.id().to_owned())
        })
        .await
        .ok()
        .flatten()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> Option<String> {
        Some(name.into())
    }

    #[test]
    fn new_headphones_count_once_they_have_stayed() {
        let mut watch = Watch::new(id("speakers"));
        assert!(!watch.moved(id("speakers")));
        assert!(!watch.moved(id("speakers")));
        assert!(!watch.moved(id("bluetooth")), "it may hand back");
        assert!(watch.moved(id("bluetooth")));
    }

    #[test]
    fn a_short_visit_or_no_output_moves_nothing() {
        let mut watch = Watch::new(id("speakers"));
        for default in [id("bluetooth"), id("speakers"), None, None, id("bluetooth")] {
            assert!(!watch.moved(default));
        }
        assert!(!watch.moved(id("speakers")));
        assert!(!watch.moved(id("speakers")));
    }

    #[test]
    fn an_output_that_appears_after_a_start_without_one_counts() {
        let mut watch = Watch::new(None);
        assert!(!watch.moved(None));
        assert!(!watch.moved(id("bluetooth")));
        assert!(watch.moved(id("bluetooth")));
    }

    #[tokio::test]
    async fn asking_for_the_default_output_never_fails() {
        // A build machine may have no output; the same one answers twice.
        assert_eq!(current().await, current().await);
    }
}
