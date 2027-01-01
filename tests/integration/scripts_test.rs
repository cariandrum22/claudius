#[cfg(test)]
mod tests {
    use assert_cmd::Command;
    use predicates::prelude::*;
    use std::path::Path;
    use tempfile::TempDir;

    fn script(path: &str, work: &TempDir) -> Command {
        let mut command = Command::new("bash");
        command
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
            .current_dir(work.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", work.path())
            .env("XDG_CONFIG_HOME", work.path().join("config"));
        command
    }

    #[test]
    fn demo_expands_nested_values_outside_the_checkout() {
        let work = TempDir::new().unwrap();
        script("examples/variable_expansion_demo.sh", &work)
            .env("CLAUDIUS_BIN", env!("CARGO_BIN_EXE_claudius"))
            .env("API_ENDPOINT", "parent-value")
            .assert()
            .success()
            .stdout(predicate::str::contains("BASE_URL=https://api.example.com/12345/v1"))
            .stdout(predicate::str::contains(
                "API_ENDPOINT=https://api.example.com:8443/v2/production",
            ));
    }

    #[test]
    fn profiling_help_uses_the_current_command_and_report_format() {
        let work = TempDir::new().unwrap();
        script("scripts/profile.sh", &work)
            .arg("--help")
            .assert()
            .success()
            .stdout(predicate::str::contains("--pprof -- secrets run --"))
            .stdout(predicate::str::contains("secret values"))
            .stdout(predicate::str::contains("profile-run-command-"))
            .stdout(predicate::str::contains(".pb"));
    }
}
