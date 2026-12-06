#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
fn main() {
    direct_navigation_guidance::entry(direct_navigation_guidance::Role::ServerClient);
}
