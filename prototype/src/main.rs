// Menu bar front-end for `killswitch` (https://github.com/vpn-kill-switch/killswitch).
// Enable/Disable run killswitch as root via the macOS admin password prompt.

use std::{fs, process::Command, sync::Arc, thread, time::Duration};

use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::macos::{ActivationPolicy, EventLoopExtMacOS},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    TrayIconBuilder,
};

const KILLSWITCH: &str = "/opt/homebrew/bin/killswitch";
const VPN_IP: &str = "198.51.100.37";
// Lives in /tmp on purpose: pf rules and /tmp are both cleared on reboot.
const STATE_FILE: &str = "/tmp/killswitch-menubar.state";

enum UserEvent {
    Menu(MenuEvent),
    Tick,
    Done(Result<Option<String>, String>), // Ok(Some(tunnel)) = enabled, Ok(None) = disabled
}

/// Tunnel the VPN routes through: the interface of the `0/1` route, e.g. utun5.
fn vpn_tunnel() -> Option<String> {
    let out = Command::new("netstat").args(["-rn", "-f", "inet"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("0/1 "))
        .filter_map(|l| l.split_whitespace().last())
        .find(|i| i.starts_with("utun"))
        .map(str::to_string)
}

/// Tunnel the kill switch was enabled for, if it is on.
fn enabled_tunnel() -> Option<String> {
    fs::read_to_string(STATE_FILE).ok().map(|s| s.trim().to_string())
}

fn run_as_admin(cmd: &str) -> Result<(), String> {
    let script = format!("do shell script \"{cmd}\" with administrator privileges");
    let out = Command::new("osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn main() {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory); // no Dock icon

    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = proxy.send_event(UserEvent::Menu(e));
    })));
    let proxy = event_loop.create_proxy();
    thread::spawn(move || loop {
        let _ = proxy.send_event(UserEvent::Tick);
        thread::sleep(Duration::from_secs(3));
    });
    let proxy = event_loop.create_proxy();

    let status = MenuItem::new("", false, None);
    let vpn = MenuItem::new("", false, None);
    let enable = MenuItem::new("Enable", true, None);
    let disable = MenuItem::new("Disable", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &status,
        &vpn,
        &PredefinedMenuItem::separator(),
        &enable,
        &disable,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .unwrap();

    let mut tray = None;
    let mut busy = false;
    let mut error: Option<String> = None;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {
                tray = Some(
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_title("KS")
                        .with_tooltip("VPN kill switch")
                        .build()
                        .unwrap(),
                );
            }
            Event::UserEvent(UserEvent::Menu(e)) if !busy => {
                if e.id == quit.id() {
                    *control_flow = ControlFlow::Exit;
                } else if e.id == enable.id() {
                    match vpn_tunnel() {
                        None => error = Some("Connect the VPN first".into()),
                        Some(tunnel) => {
                            busy = true;
                            let p = proxy.clone();
                            thread::spawn(move || {
                                let r = run_as_admin(&format!("{KILLSWITCH} -e --ipv4 {VPN_IP} --local"))
                                    .map(|_| Some(tunnel));
                                let _ = p.send_event(UserEvent::Done(r));
                            });
                        }
                    }
                } else if e.id == disable.id() {
                    busy = true;
                    let p = proxy.clone();
                    thread::spawn(move || {
                        let r = run_as_admin(&format!("{KILLSWITCH} -d")).map(|_| None);
                        let _ = p.send_event(UserEvent::Done(r));
                    });
                }
            }
            Event::UserEvent(UserEvent::Done(r)) => {
                busy = false;
                error = None;
                match r {
                    Ok(Some(tunnel)) => {
                        let _ = fs::write(STATE_FILE, tunnel);
                    }
                    Ok(None) => {
                        let _ = fs::remove_file(STATE_FILE);
                    }
                    Err(e) if e.contains("-128") => {} // user cancelled the password prompt
                    Err(e) => error = Some(e),
                }
            }
            _ => {}
        }

        // Refresh the menu after every event (ticks included).
        let Some(tray) = &tray else { return };
        let on = enabled_tunnel();
        let current = vpn_tunnel();
        let changed = matches!((&on, &current), (Some(a), Some(b)) if a != b);

        let (title, text) = match (&on, changed) {
            (None, _) => ("KS off", "Kill switch: OFF".to_string()),
            (Some(_), true) => ("KS !", "Tunnel changed: re-enable to restore internet".to_string()),
            (Some(t), false) => ("KS on", format!("Kill switch: ON ({t})")),
        };
        tray.set_title(Some(if busy { "KS …" } else { title }));
        status.set_text(match &error {
            Some(e) => format!("Error: {e}"),
            None => text,
        });
        vpn.set_text(match &current {
            Some(t) => format!("VPN: connected ({t})"),
            None => "VPN: not connected".to_string(),
        });
        enable.set_text(if changed { "Re-enable for new tunnel" } else { "Enable" });
        enable.set_enabled(!busy && (on.is_none() || changed));
        disable.set_enabled(!busy && on.is_some());
    });
}
