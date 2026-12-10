use crate::storage::{AppConfig, LocalStore, SavedState, extract_vless, parse_secret_csv};
use crate::tc3::{InstanceInfo, TencentClient, XRAY_INSTALL_SCRIPT};
use eframe::{App, Frame, egui};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

enum WorkerMsg {
    Log(String),
    Instances(Vec<InstanceInfo>),
    StateUpdated(SavedState, bool),
    Done,
}

pub struct CvmManagerApp {
    store: LocalStore,
    config: AppConfig,
    state: SavedState,
    instance_id_input: String,
    csv_input: String,
    show_settings: bool,
    instances: Vec<InstanceInfo>,
    logs: Vec<String>,
    busy: bool,
    rx: Receiver<WorkerMsg>,
    tx: Sender<WorkerMsg>,
    toast: Option<String>,
}

impl CvmManagerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: PathBuf) -> Self {
        configure_android_fonts(&cc.egui_ctx);
        configure_mobile_style(&cc.egui_ctx);

        let store = LocalStore::new(data_dir);
        let config = store.load_config();
        let state = store.load_state();
        let instance_id_input = state.id.clone();
        let show_settings = config.secret_id.is_empty() || config.secret_key.is_empty();
        let (tx, rx) = mpsc::channel();

        Self {
            store,
            config,
            state,
            instance_id_input,
            csv_input: String::new(),
            show_settings,
            instances: Vec::new(),
            logs: vec!["就绪。请配置腾讯云密钥后点击操作按钮。".to_string()],
            busy: false,
            rx,
            tx,
            toast: None,
        }
    }

    fn append_log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 200 {
            let drain = self.logs.len() - 200;
            self.logs.drain(0..drain);
        }
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Log(line) => self.append_log(line),
                WorkerMsg::Instances(list) => {
                    self.instances = list;
                }
                WorkerMsg::StateUpdated(new_state, copy_vless) => {
                    if !new_state.id.is_empty() {
                        self.instance_id_input = new_state.id.clone();
                    }
                    if copy_vless && !new_state.vless.is_empty() {
                        ctx.copy_text(new_state.vless.clone());
                        self.toast = Some("VLESS 链接已复制到剪贴板".to_string());
                        self.append_log("VLESS 链接已复制到剪贴板");
                    }
                    if let Err(e) = self.store.save_state(&new_state) {
                        self.append_log(format!("保存 state.json 失败: {e}"));
                    }
                    self.state = new_state;
                }
                WorkerMsg::Done => {
                    self.busy = false;
                }
            }
        }
    }

    fn spawn_create_and_install(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy = true;
        self.toast = None;
        self.append_log(format!(
            "[c] 正在通过模板 {} ({}) 创建 CVM 实例...",
            cfg.launch_template_id, cfg.region
        ));

        thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let cli = TencentClient::new(cfg.secret_id, cfg.secret_key, cfg.region)?;
                let iid = cli.run_instances(&cfg.launch_template_id)?;
                let _ = tx.send(WorkerMsg::Log(format!("CREATED: {iid}")));
                let _ = tx.send(WorkerMsg::StateUpdated(
                    SavedState {
                        id: iid.clone(),
                        status: "CREATED".to_string(),
                        vless: String::new(),
                        output: String::new(),
                    },
                    false,
                ));
                ctx.request_repaint();

                run_tat_workflow(&cli, &iid, &tx, &ctx)?;
                Ok(())
            })();

            if let Err(e) = result {
                let _ = tx.send(WorkerMsg::Log(format!("错误: {e}")));
            }
            let _ = tx.send(WorkerMsg::Done);
            ctx.request_repaint();
        });
    }

    fn spawn_run_script(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let iid = self.instance_id_input.trim().to_string();
        if iid.is_empty() {
            self.append_log("请先输入或选择一个实例 ID");
            return;
        }
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy = true;
        self.toast = None;
        self.append_log(format!("[r] 开始在实例 {iid} 上执行 Xray Reality 安装脚本..."));

        thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let cli = TencentClient::new(cfg.secret_id, cfg.secret_key, cfg.region)?;
                run_tat_workflow(&cli, &iid, &tx, &ctx)?;
                Ok(())
            })();

            if let Err(e) = result {
                let _ = tx.send(WorkerMsg::Log(format!("错误: {e}")));
            }
            let _ = tx.send(WorkerMsg::Done);
            ctx.request_repaint();
        });
    }

    fn spawn_delete(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let iid = self.instance_id_input.trim().to_string();
        if iid.is_empty() {
            self.append_log("请先输入或选择一个实例 ID");
            return;
        }
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy = true;
        self.toast = None;
        self.append_log(format!("[d] 正在销毁实例 {iid}..."));

        thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let cli = TencentClient::new(cfg.secret_id, cfg.secret_key, cfg.region)?;
                cli.terminate_instances(&iid)?;
                let _ = tx.send(WorkerMsg::Log(format!("DELETED: {iid}")));
                let _ = tx.send(WorkerMsg::StateUpdated(
                    SavedState {
                        id: iid,
                        status: "DELETED".to_string(),
                        vless: String::new(),
                        output: String::new(),
                    },
                    false,
                ));
                Ok(())
            })();

            if let Err(e) = result {
                let _ = tx.send(WorkerMsg::Log(format!("错误: {e}")));
            }
            let _ = tx.send(WorkerMsg::Done);
            ctx.request_repaint();
        });
    }

    fn spawn_list(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy = true;
        self.toast = None;
        self.append_log("[l] 正在查询 CVM 实例列表...");

        thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let cli = TencentClient::new(cfg.secret_id, cfg.secret_key, cfg.region)?;
                let list = cli.describe_instances()?;
                let _ = tx.send(WorkerMsg::Log(format!("共查询到 {} 台实例", list.len())));
                for item in &list {
                    let ips = if item.public_ips.is_empty() {
                        "-".to_string()
                    } else {
                        item.public_ips.join(", ")
                    };
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "  {} | {} | {}",
                        item.instance_id, item.instance_state, ips
                    )));
                }
                let _ = tx.send(WorkerMsg::Instances(list));
                Ok(())
            })();

            if let Err(e) = result {
                let _ = tx.send(WorkerMsg::Log(format!("错误: {e}")));
            }
            let _ = tx.send(WorkerMsg::Done);
            ctx.request_repaint();
        });
    }
}

fn run_tat_workflow(
    cli: &TencentClient,
    iid: &str,
    tx: &Sender<WorkerMsg>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let _ = tx.send(WorkerMsg::Log(format!("等待 TAT Agent 在 {iid} 上线...")));
    ctx.request_repaint();

    let mut waits = 0u32;
    loop {
        if cli.is_tat_agent_online(iid)? {
            break;
        }
        waits += 1;
        if waits > 120 {
            return Err("等待 TAT Agent 上线超时（10 分钟）".to_string());
        }
        if waits % 3 == 0 {
            let _ = tx.send(WorkerMsg::Log(format!(
                "TAT Agent 尚未在线，已等待 {}s...",
                waits * 5
            )));
            ctx.request_repaint();
        }
        thread::sleep(Duration::from_secs(5));
    }

    let _ = tx.send(WorkerMsg::Log("TAT Agent 已在线，正在下发 xray-reality-install.sh...".to_string()));
    ctx.request_repaint();

    let inv_id = cli.run_tat_script(iid, XRAY_INSTALL_SCRIPT)?;
    let _ = tx.send(WorkerMsg::Log(format!(
        "命令已下发 (InvocationId: {inv_id})，等待执行完成..."
    )));
    ctx.request_repaint();

    loop {
        if let Some(task) = cli.describe_invocation_task(&inv_id)? {
            let st = task.status.as_str();
            if st != "PENDING" && st != "DELIVERING" && st != "RUNNING" {
                let vless = extract_vless(&task.output);
                let _ = tx.send(WorkerMsg::Log(format!(
                    "任务状态: {st}\n{}",
                    task.output.trim()
                )));
                let _ = tx.send(WorkerMsg::StateUpdated(
                    SavedState {
                        id: iid.to_string(),
                        status: task.status,
                        vless: vless.clone(),
                        output: task.output.trim().to_string(),
                    },
                    !vless.is_empty(),
                ));
                ctx.request_repaint();
                return Ok(());
            }
        }
        thread::sleep(Duration::from_secs(5));
    }
}

impl App for CvmManagerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut Frame) {
        let ctx = ui.ctx().clone();
        self.poll_worker(&ctx);

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Top safe margin for Android status bar
                    ui.add_space(28.0);

                    ui.horizontal(|ui| {
                        ui.heading("TXY CVM Manager");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(if self.show_settings { "收起配置" } else { "密钥配置" })
                                .clicked()
                            {
                                self.show_settings = !self.show_settings;
                            }
                        });
                    });

                    ui.label(
                        egui::RichText::new("纯 Rust · Android 17 v3.2 混合抗量子签名")
                            .small()
                            .weak(),
                    );
                    ui.add_space(8.0);

                    if self.show_settings {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new("腾讯云 API 配置").strong());
                            ui.add_space(4.0);

                            ui.label("SecretId:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.config.secret_id)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("AKID..."),
                            );

                            ui.label("SecretKey:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.config.secret_key)
                                    .password(true)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("输入 SecretKey"),
                            );

                            ui.horizontal(|ui| {
                                ui.label("地域:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.config.region)
                                        .desired_width(120.0),
                                );
                                ui.label("模板:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.config.launch_template_id)
                                        .desired_width(f32::INFINITY),
                                );
                            });

                            ui.add_space(4.0);
                            ui.label("快速导入 SecretKey.csv 文本:");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.csv_input)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("粘贴 SecretKey.csv 内容（支持含表头或两列逗号分隔）"),
                            );

                            ui.horizontal(|ui| {
                                if ui.button("解析 CSV").clicked() {
                                    match parse_secret_csv(&self.csv_input) {
                                        Ok((sid, skey)) => {
                                            self.config.secret_id = sid;
                                            self.config.secret_key = skey;
                                            self.csv_input.clear();
                                            let _ = self.store.save_config(&self.config);
                                            self.toast = Some("已导入并保存密钥".to_string());
                                        }
                                        Err(e) => {
                                            self.toast = Some(format!("CSV 解析失败: {e}"));
                                        }
                                    }
                                }
                                if ui.button("保存配置").clicked() {
                                    match self.store.save_config(&self.config) {
                                        Ok(()) => {
                                            self.toast = Some("配置已保存".to_string());
                                            self.show_settings = false;
                                        }
                                        Err(e) => {
                                            self.toast = Some(format!("保存失败: {e}"));
                                        }
                                    }
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }

                    // Active Instance ID + Action Buttons
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("当前实例 ID:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.instance_id_input)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("ins-xxxxxxxx"),
                            );
                        });

                        ui.add_space(8.0);

                        let btn_height = 42.0;
                        ui.add_enabled_ui(!self.busy, |ui| {
                            ui.columns(2, |cols| {
                                if cols[0]
                                    .add_sized(
                                        [cols[0].available_width(), btn_height],
                                        egui::Button::new("创建并安装 (c)"),
                                    )
                                    .clicked()
                                {
                                    let _ = self.store.save_config(&self.config);
                                    self.spawn_create_and_install(&ctx);
                                }
                                if cols[1]
                                    .add_sized(
                                        [cols[1].available_width(), btn_height],
                                        egui::Button::new("重跑脚本 (r)"),
                                    )
                                    .clicked()
                                {
                                    let _ = self.store.save_config(&self.config);
                                    self.spawn_run_script(&ctx);
                                }
                            });
                            ui.add_space(6.0);
                            ui.columns(2, |cols| {
                                if cols[0]
                                    .add_sized(
                                        [cols[0].available_width(), btn_height],
                                        egui::Button::new("查询列表 (l)"),
                                    )
                                    .clicked()
                                {
                                    let _ = self.store.save_config(&self.config);
                                    self.spawn_list(&ctx);
                                }
                                if cols[1]
                                    .add_sized(
                                        [cols[1].available_width(), btn_height],
                                        egui::Button::new(
                                            egui::RichText::new("销毁实例 (d)")
                                                .color(egui::Color32::from_rgb(255, 120, 120)),
                                        ),
                                    )
                                    .clicked()
                                {
                                    let _ = self.store.save_config(&self.config);
                                    self.spawn_delete(&ctx);
                                }
                            });
                        });

                        if self.busy {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("执行中，请稍候...");
                            });
                        }
                        if let Some(t) = &self.toast {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(t)
                                    .color(egui::Color32::from_rgb(130, 220, 150)),
                            );
                        }
                    });

                    // VLESS Link Card
                    if !self.state.vless.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("VLESS 链接").strong());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("复制链接").clicked() {
                                            ctx.copy_text(self.state.vless.clone());
                                            self.toast = Some("已复制 VLESS 链接".to_string());
                                        }
                                    },
                                );
                            });
                            let mut vless_ro = self.state.vless.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut vless_ro)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    }

                    // Instance List
                    if !self.instances.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new("实例列表").strong());
                            for item in &self.instances {
                                ui.horizontal(|ui| {
                                    if ui.button(&item.instance_id).clicked() {
                                        self.instance_id_input = item.instance_id.clone();
                                    }
                                    ui.label(&item.instance_state);
                                    ui.label(item.public_ips.join(", "));
                                });
                            }
                        });
                    }

                    // Logs
                    ui.add_space(8.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("执行日志").strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("清空").clicked() {
                                        self.logs.clear();
                                    }
                                },
                            );
                        });
                        let mut log_text = self.logs.join("\n");
                        ui.add(
                            egui::TextEdit::multiline(&mut log_text)
                                .desired_rows(12)
                                .desired_width(f32::INFINITY)
                                .code_editor(),
                        );
                    });

                    // Bottom safe margin for Android navigation bar
                    ui.add_space(40.0);
                });
        });
    }
}

fn configure_mobile_style(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut style = (*ctx.style_of(theme)).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        for (_text_style, font_id) in style.text_styles.iter_mut() {
            font_id.size = (font_id.size * 1.15).max(14.0);
        }
        ctx.set_style_of(theme, style);
    }
}

fn configure_android_fonts(ctx: &egui::Context) {
    let candidates = [
        "/system/fonts/NotoSansCJK-Regular.ttc",
        "/system/fonts/NotoSerifCJK-Regular.ttc",
        "/system/fonts/DroidSansFallback.ttf",
        "/system/fonts/NotoSansSC-Regular.otf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "android_cjk".to_owned(),
                egui::FontData::from_owned(bytes).into(),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "android_cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("android_cjk".to_owned());
            ctx.set_fonts(fonts);
            log::info!("Loaded Android CJK font from {path}");
            return;
        }
    }
    log::warn!("No system CJK font found; falling back to default egui font");
}
