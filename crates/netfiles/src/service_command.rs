use std::process::Command;

use clap::ValueEnum;

use crate::catalog::Catalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ServiceRole {
    Host,
    Mount,
}

impl ServiceRole {
    fn command(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Mount => "mount",
        }
    }
}

fn run_checked(program: &str, args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new(program).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("{program} {} failed with {status}", args.join(" "))
    }
}

#[cfg(target_os = "linux")]
mod systemd {
    use std::path::PathBuf;

    use anyhow::Context;

    use super::{ServiceRole, run_checked};
    use crate::catalog::{Catalog, Message};

    struct Unit {
        name: String,
        path: PathBuf,
        system: bool,
    }

    impl Unit {
        fn of(role: ServiceRole) -> anyhow::Result<Self> {
            let name = format!("netfiles-{}.service", role.command());
            let system = runs_as_root();
            let dir = if system {
                PathBuf::from("/etc/systemd/system")
            } else {
                dirs::config_dir()
                    .context("cannot determine the configuration directory")?
                    .join("systemd")
                    .join("user")
            };
            Ok(Self {
                path: dir.join(&name),
                name,
                system,
            })
        }

        fn systemctl(&self, args: &[&str]) -> anyhow::Result<()> {
            let mut all = Vec::with_capacity(args.len() + 1);
            if !self.system {
                all.push("--user");
            }
            all.extend_from_slice(args);
            run_checked("systemctl", &all)
        }

        fn text(&self, role: ServiceRole) -> anyhow::Result<String> {
            let executable = std::env::current_exe()?;
            let wanted_by = if self.system {
                "multi-user.target"
            } else {
                "default.target"
            };
            Ok(format!(
                "[Unit]\nDescription=Net Files {command}\nWants=network-online.target\nAfter=network-online.target\n\n[Service]\nExecStart=\"{executable}\" {command}\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy={wanted_by}\n",
                command = role.command(),
                executable = executable.display(),
            ))
        }
    }

    pub fn install(catalog: &Catalog, role: ServiceRole) -> anyhow::Result<()> {
        let unit = Unit::of(role)?;
        if let Some(parent) = unit.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&unit.path, unit.text(role)?)
            .with_context(|| format!("cannot write {}", unit.path.display()))?;
        unit.systemctl(&["daemon-reload"])?;
        unit.systemctl(&["enable", "--now", &unit.name])?;
        if !unit.system {
            let user = std::env::var("USER").unwrap_or_default();
            if run_checked("loginctl", &["enable-linger", &user]).is_err() {
                println!("{}", catalog.text(Message::ServiceLingerHint, &[]));
            }
        }
        println!(
            "{}",
            catalog.text(
                Message::ServiceInstalled,
                &[("name", &unit.name), ("path", &unit.path.display())]
            )
        );
        Ok(())
    }

    pub fn uninstall(catalog: &Catalog, role: ServiceRole) -> anyhow::Result<()> {
        let unit = Unit::of(role)?;
        let _ = unit.systemctl(&["disable", "--now", &unit.name]);
        let _ = std::fs::remove_file(&unit.path);
        unit.systemctl(&["daemon-reload"])?;
        println!(
            "{}",
            catalog.text(Message::ServiceRemoved, &[("name", &unit.name)])
        );
        Ok(())
    }

    fn runs_as_root() -> bool {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find_map(|line| line.strip_prefix("Uid:"))
                    .and_then(|ids| ids.split_whitespace().next().map(|id| id == "0"))
            })
            .unwrap_or(false)
    }
}

#[cfg(windows)]
mod scheduled_task {
    use super::{ServiceRole, run_checked};
    use crate::catalog::{Catalog, Message};

    const TASK_NAME: &str = "NetFiles Host";
    const FIREWALL_RULE: &str = "Net Files";

    fn quoted(text: &str) -> String {
        format!("'{}'", text.replace('\'', "''"))
    }

    fn powershell(script: &str) -> anyhow::Result<()> {
        run_checked(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ],
        )
    }

    pub fn install(catalog: &Catalog, role: ServiceRole) -> anyhow::Result<()> {
        if role == ServiceRole::Mount {
            anyhow::bail!(catalog.text(Message::MountUnsupportedSystem, &[]));
        }
        let executable = std::env::current_exe()?.display().to_string();
        let user = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap_or_default(),
            std::env::var("USERNAME").unwrap_or_default()
        );
        let script = format!(
            "$ErrorActionPreference = 'Stop'
$action = New-ScheduledTaskAction -Execute {executable} -Argument {command}
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId {user} -LogonType S4U -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName {task} -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName {task}
if (-not (Get-NetFirewallRule -DisplayName {rule} -ErrorAction SilentlyContinue)) {{
  New-NetFirewallRule -DisplayName {rule} -Direction Inbound -Protocol UDP -LocalPort 7443-7444 -Action Allow -Profile Private,Domain | Out-Null
}}",
            executable = quoted(&executable),
            command = quoted(role.command()),
            user = quoted(&user),
            task = quoted(TASK_NAME),
            rule = quoted(FIREWALL_RULE),
        );
        powershell(&script)
            .map_err(|_| anyhow::anyhow!(catalog.text(Message::ServiceNeedsAdmin, &[])))?;
        println!(
            "{}",
            catalog.text(
                Message::ServiceInstalled,
                &[("name", &TASK_NAME), ("path", &"Task Scheduler")]
            )
        );
        Ok(())
    }

    pub fn uninstall(catalog: &Catalog, _role: ServiceRole) -> anyhow::Result<()> {
        let script = format!(
            "Stop-ScheduledTask -TaskName {task} -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName {task} -Confirm:$false -ErrorAction Stop",
            task = quoted(TASK_NAME)
        );
        powershell(&script)
            .map_err(|_| anyhow::anyhow!(catalog.text(Message::ServiceNeedsAdmin, &[])))?;
        println!(
            "{}",
            catalog.text(Message::ServiceRemoved, &[("name", &TASK_NAME)])
        );
        Ok(())
    }
}

pub fn install(catalog: &Catalog, role: ServiceRole) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    return systemd::install(catalog, role);
    #[cfg(windows)]
    return scheduled_task::install(catalog, role);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = role;
        anyhow::bail!(catalog.text(crate::catalog::Message::ServiceUnsupported, &[]))
    }
}

pub fn uninstall(catalog: &Catalog, role: ServiceRole) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    return systemd::uninstall(catalog, role);
    #[cfg(windows)]
    return scheduled_task::uninstall(catalog, role);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = role;
        anyhow::bail!(catalog.text(crate::catalog::Message::ServiceUnsupported, &[]))
    }
}
