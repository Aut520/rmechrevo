// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

fn main() -> Result<(), Box<dyn std::error::Error>> {
    rmechrevo_core::daemon_service::run_daemon_entrypoint()
}
