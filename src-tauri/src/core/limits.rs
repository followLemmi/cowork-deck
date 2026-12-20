//! What each connected AI has left.

use super::Core;

/// How long the whole snapshot may take.
///
/// Generous, and it can be: this is never on the paint tick. The registry's TTL
/// keeps it to once every five minutes per provider, and the frontend draws the
/// block from the previous answer while this one is in flight. The number is set
/// by the slowest thing inside it — a whole `claude` process, measured at about
/// four seconds — with room for a machine under load.
const USAGE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

impl Core {
    /// What every connected AI has left, and where each number came from.
    ///
    /// `force` is "read again", and the moment a limit banner goes past on a PTY:
    /// the two cases where a cached "you are fine" is a lie.
    ///
    /// A blocking body behind `command(async)`, which is how `config_paths` next
    /// door does it: every provider in here may start a process and read files, and
    /// Tauri runs an `(async)`-marked synchronous command on its thread pool. An
    /// `async fn` would put that work on the runtime's own threads and every other
    /// command behind it.
    pub fn usage_snapshot(&self, force: bool) -> Vec<crate::usage::model::AiUsage> {
        let now = chrono::Utc::now().timestamp_millis();
        self.usage.snapshot(now, force, USAGE_DEADLINE)
    }

    /// Forget the refusals this app watched happen, for one provider.
    ///
    /// The escape hatch the observed source needs: a parser can be wrong, and an app
    /// insisting the budget is spent while sessions are plainly running would be
    /// worse than one that never said so. Reached from the dialog, and it clears the
    /// cache too so the next read is not the same stale answer.
    pub fn usage_clear_observed(&self, provider: String) {
        crate::usage::observed::clear(&provider);
        self.usage.invalidate(&provider);
    }
}
