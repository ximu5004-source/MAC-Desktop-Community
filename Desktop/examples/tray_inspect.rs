#[path = "../src/tray/discovery.rs"]
mod discovery;

use windows::{
    Win32::{System::Com::*, UI::Accessibility::*},
    core::Result,
};

fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }
    let result = inspect();
    unsafe { CoUninitialize() };
    result
}

fn inspect() -> Result<()> {
    let scan = discovery::read()?;
    println!(
        "sources {} expandable={}",
        scan.stats,
        discovery::chevron().is_some()
    );
    for hidden in [false, true] {
        let ready = if hidden {
            scan.hidden_ready
        } else {
            scan.main_ready
        };
        let items = scan.buttons.iter().filter(|b| b.hidden == hidden);
        let region = if hidden { "overflow" } else { "main" };
        println!("{region} ready={ready} count={}", items.clone().count());
        for button in items {
            let invoke = unsafe {
                button
                    .element
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .is_ok()
            };
            let multiline = button.title.lines().nth(1).is_some();
            println!("  {} invoke={invoke} multiline={multiline}", button.name);
        }
    }
    Ok(())
}
