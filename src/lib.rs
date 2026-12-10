#![cfg(target_os = "android")]

mod app;
mod storage;
mod tc3;

use android_logger::{Config, init_once};
use app::CvmManagerApp;
use eframe::{NativeOptions, run_native};
use log::LevelFilter;
use std::path::PathBuf;
use winit::platform::android::activity::AndroidApp;

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    init_once(Config::default().with_max_level(LevelFilter::Info));

    let data_dir = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/tencent_cvm_xray"));

    let options = NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };

    run_native(
        "TXY CVM Manager",
        options,
        Box::new(move |cc| Ok(Box::new(CvmManagerApp::new(cc, data_dir)))),
    )
    .expect("Failed to start eframe on Android");
}
