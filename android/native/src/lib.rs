//! Android shell. All application code lives in `direct-navigation-guidance`;
//! this cdylib only provides the `android_main` symbol that NativeActivity loads.
#![cfg(target_os = "android")]

use android_activity::AndroidApp;

#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("DNG"),
    );
    std::panic::set_hook(Box::new(|info| {
        log::error!("panic: {info}");
    }));
    direct_navigation_guidance::android_entry(app);
}
