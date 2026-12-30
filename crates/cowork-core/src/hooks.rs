
/// The memory client on its own, for an agent that reports everything else itself.
pub fn memory_command(reporter_path: &str, port: u16, session: &str, workspace: Option<&str>) -> String {
    let workspace = workspace.filter(|w| !w.trim().is_empty()).unwrap_or("-");
    format!("\"{reporter_path}\" memory {port} {session} {workspace}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session outside a project still has the argument, so that nothing shifts.
    #[test]
    fn the_memory_client_is_told_the_project_or_a_dash() {
        assert_eq!(memory_command("/o p/r", 7, "s", Some("ws-1")), "\"/o p/r\" memory 7 s ws-1");
        assert_eq!(memory_command("/r", 7, "s", Some(" ")), "\"/r\" memory 7 s -");
        assert_eq!(memory_command("/r", 7, "s", None), "\"/r\" memory 7 s -");
    }
}
