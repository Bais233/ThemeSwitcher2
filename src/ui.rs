// ui.rs — ThemeSwitcher2 玻璃仪表盘(Slint 软件渲染版)
// 数据源: 引擎的本机控制接口 127.0.0.1:27125
// 以独立进程运行: main.rs 收到 --ui 参数后调用 run(); 与引擎进程互不影响
slint::include_modules!();

use crate::location::{self, Input};
use slint::Model;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

const BASE: &str = "http://127.0.0.1:27125";

static CFG: Mutex<Option<serde_json::Value>> = Mutex::new(None);
static SCHEMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn get_json(path: &str) -> Option<serde_json::Value> {
    let resp = ureq::get(&format!("{}{}", BASE, path))
        .timeout(Duration::from_secs(2))
        .call()
        .ok()?;
    serde_json::from_str(&resp.into_string().ok()?).ok()
}

fn post(path: &str, body: Option<serde_json::Value>) -> bool {
    let req = ureq::post(&format!("{}{}", BASE, path)).timeout(Duration::from_secs(2));
    let req = match body {
        Some(v) => req.set("Content-Type", "application/json").send_string(&v.to_string()),
        None => req.send_string(""),
    };
    req.is_ok()
}

fn save_all(weak: slint::Weak<Dashboard>, cfg: serde_json::Value) {
    // 定位与其他开关共用设置。串行写入，避免上一个保存未完成时丢掉新地点。
    static SAVER: OnceLock<mpsc::Sender<serde_json::Value>> = OnceLock::new();
    if !cfg.is_object() {
        return;
    }
    let tx = SAVER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<serde_json::Value>();
        std::thread::spawn(move || {
            while let Ok(cfg) = rx.recv() {
                let cfg = rx.try_iter().last().unwrap_or(cfg);
                let ok = match ureq::post(&format!("{BASE}/settings"))
                    .timeout(Duration::from_secs(2))
                    .set("Content-Type", "application/json")
                    .send_string(&cfg.to_string())
                {
                    Ok(_) => true,
                    Err(ureq::Error::Transport(_)) => {
                        // 引擎不在线时直接落盘，不绕过引擎返回的校验错误。
                        serde_json::from_value::<crate::settings::Settings>(cfg)
                            .is_ok_and(|s| crate::settings::save(&s).is_ok())
                    }
                    Err(_) => false,
                };
                flash_saved(weak.clone(), ok);
            }
        });
        tx
    });
    let _ = tx.send(cfg);
}

fn flash_saved(weak: slint::Weak<Dashboard>, ok: bool) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_save_ok(ok);
            ui.set_save_flash(true);
        }
        slint::Timer::single_shot(Duration::from_secs(3), move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_save_flash(false);
            }
        });
    });
}

fn set_location(ui: &Dashboard, point: &str, name: &str) {
    let cfg = {
        let mut guard = CFG.lock().unwrap();
        let Some(cfg) = guard.as_mut() else { return };
        cfg["location"] = point.into();
        cfg["locationName"] = name.into();
        cfg.clone()
    };
    ui.set_loc_input(if name.is_empty() { point } else { name }.into());
    ui.set_loc_dirty(false);
    ui.set_loc_search(false);
    ui.set_loc_choices(Default::default());
    ui.set_loc_error("".into());
    save_all(ui.as_weak(), cfg);
}

fn apply_location(ui: &Dashboard) {
    if !ui.get_loc_dirty() || !ui.get_loc_ready() {
        return;
    }
    if ui.get_loc_mode() == 0 {
        set_location(ui, "", "");
        return;
    }
    match location::parse(&ui.get_loc_input()) {
        Err(message) => ui.set_loc_error(message.into()),
        Ok(Input::Auto) => ui.set_loc_error("请填写城市名或坐标".into()),
        Ok(Input::Coordinates(point)) => set_location(ui, &point, ""),
        Ok(Input::Place(query)) => {
            if ui.get_loc_busy() || ui.get_loc_choices().row_count() > 0 {
                return;
            }
            ui.set_loc_error("".into());
            ui.set_loc_busy(true);
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let result = location::search(&query);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    ui.set_loc_busy(false);
                    if !ui.get_loc_dirty() || ui.get_loc_mode() != 1 || ui.get_loc_input().trim() != query {
                        return;
                    }
                    match result {
                        Ok(places) => {
                            let choices: Vec<LocationChoice> = places.into_iter().map(|p| {
                                LocationChoice { name: p.name.into(), point: p.point.into() }
                            }).collect();
                            ui.set_loc_choices(slint::ModelRc::new(slint::VecModel::from(choices)));
                        }
                        Err(message) => ui.set_loc_error(message.into()),
                    }
                });
            });
        }
    }
}

fn bind_location(ui: &Dashboard) {
    let weak = ui.as_weak();
    {
        let weak = weak.clone();
        ui.on_location_edited(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_loc_dirty(true);
            ui.set_loc_choices(Default::default());
            ui.set_loc_error("".into());
            ui.set_loc_search(matches!(location::parse(&ui.get_loc_input()), Ok(Input::Place(_))));
        });
    }
    {
        let weak = weak.clone();
        ui.on_apply_location(move || {
            if let Some(ui) = weak.upgrade() {
                apply_location(&ui);
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_pick_location(move |name, point| {
            if let Some(ui) = weak.upgrade() {
                set_location(&ui, &point, &name);
            }
        });
    }
}

pub fn run() {
    // 强制软件渲染: GT730 上零 GPU 依赖
    std::env::set_var("SLINT_BACKEND", "software");
    // 渲染/调试: SLINT_DARK=1 强制深色样式(默认跟随系统); 须在编译 UI 前设置
    if std::env::var("SLINT_DARK").is_ok() && std::env::var("SLINT_STYLE").is_err() {
        std::env::set_var("SLINT_STYLE", "fluent-dark");
    }

    let ui = Dashboard::new().unwrap();
    let weak = ui.as_weak();

    // 设置可从本地恢复，读取指针方案超时不应导致定位控件不可用。
    {
        let weak = weak.clone();
        std::thread::spawn(move || {
            let s = get_json("/settings")
                .unwrap_or_else(|| serde_json::json!(crate::settings::load()));
            let list: Vec<String> = get_json("/schemes")
                .and_then(|data| serde_json::from_value(data["schemes"].clone()).ok())
                .unwrap_or_default();
            *SCHEMES.lock().unwrap() = list.clone();
            *CFG.lock().unwrap() = Some(s.clone());
            let light_idx = list
                .iter()
                .position(|x| *x == s["cursorLightScheme"].as_str().unwrap_or(""))
                .unwrap_or(0);
            let dark_idx = list
                .iter()
                .position(|x| *x == s["cursorDarkScheme"].as_str().unwrap_or(""))
                .unwrap_or(0);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_schemes(slint::ModelRc::new(slint::VecModel::from(
                    list.iter()
                        .map(|x| slint::SharedString::from(x.as_str()))
                        .collect::<Vec<slint::SharedString>>(),
                )));
                ui.set_light_idx(light_idx as i32);
                ui.set_dark_idx(dark_idx as i32);
                ui.set_sw_apps(s["switchApps"] == true);
                ui.set_sw_system(s["switchSystem"] == true);
                ui.set_sw_cursor(s["switchCursor"] == true);
                ui.set_sw_auto(s["autostart"] == true);
                ui.set_rise_off(s["sunriseOffsetMin"].as_i64().unwrap_or(0) as i32);
                ui.set_set_off(s["sunsetOffsetMin"].as_i64().unwrap_or(0) as i32);
                let loc = s["location"].as_str().unwrap_or("").trim();
                let name = s["locationName"].as_str().unwrap_or("").trim();
                ui.set_loc_mode(if loc.is_empty() { 0 } else { 1 });
                ui.set_loc_input(if !name.is_empty() && matches!(location::parse(loc), Ok(Input::Coordinates(_))) { name } else { loc }.into());
                ui.set_loc_ready(true);
                // 推迟时长档位: 15/30/60/120/240/480
                let mins = s["snoozeMinutes"].as_i64().unwrap_or(15);
                let snooze_idx = [15i64, 30, 60, 120, 240, 480]
                    .iter()
                    .position(|&m| m == mins)
                    .unwrap_or(0) as i32;
                ui.set_snooze_idx(snooze_idx);
            });
        });
    }

    bind_location(&ui);
    {
        let weak = weak.clone();
        ui.on_to_light_clicked(move || {
            post("/theme/light", None);
            if let Some(u) = weak.upgrade() {
                u.set_light(true);
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_to_dark_clicked(move || {
            post("/theme/dark", None);
            if let Some(u) = weak.upgrade() {
                u.set_light(false);
            }
        });
    }
    fn toggle(weak: &slint::Weak<Dashboard>, key: &'static str, v: bool) {
        if let Some(c) = CFG.lock().unwrap().as_mut() {
            c[key] = serde_json::Value::Bool(v);
        }
        let owned = CFG.lock().unwrap().clone().unwrap_or_default();
        save_all(weak.clone(), owned);
    }
    {
        let weak = weak.clone();
        ui.on_apps_toggled(move || {
            if let Some(u) = weak.upgrade() {
                toggle(&weak, "switchApps", u.get_sw_apps());
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_system_toggled(move || {
            if let Some(u) = weak.upgrade() {
                toggle(&weak, "switchSystem", u.get_sw_system());
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_cursor_toggled(move || {
            if let Some(u) = weak.upgrade() {
                toggle(&weak, "switchCursor", u.get_sw_cursor());
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_auto_toggled(move || {
            if let Some(u) = weak.upgrade() {
                toggle(&weak, "autostart", u.get_sw_auto());
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_rise_changed(move |v| {
            let v = {
                let mut guard = CFG.lock().unwrap();
                if let Some(c) = guard.as_mut() {
                    let v = v.clamp(-720, 720);
                    c["sunriseOffsetMin"] = serde_json::Value::from(v);
                    v
                } else {
                    return;
                }
            };
            if let Some(ui) = weak.upgrade() {
                ui.set_rise_off(v);
            }
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    {
        let weak = weak.clone();
        ui.on_sunset_changed(move |v| {
            let v = {
                let mut guard = CFG.lock().unwrap();
                if let Some(c) = guard.as_mut() {
                    let v = v.clamp(-720, 720);
                    c["sunsetOffsetMin"] = serde_json::Value::from(v);
                    v
                } else {
                    return;
                }
            };
            if let Some(ui) = weak.upgrade() {
                ui.set_set_off(v);
            }
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    {
        // 推迟时长档位(分钟): 15/30/60/120/240/480
        const DUR: [i64; 6] = [15, 30, 60, 120, 240, 480];
        let weak = weak.clone();
        ui.on_snooze_dur_changed(move |idx| {
            if let Some(c) = CFG.lock().unwrap().as_mut() {
                c["snoozeMinutes"] = serde_json::Value::from(DUR[idx.clamp(0, 5) as usize]);
            }
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    {
        let weak = weak.clone();
        ui.on_snooze_toggled(move |on| {
            let minutes = {
                let guard = CFG.lock().unwrap();
                guard.as_ref()
                    .and_then(|c| c["snoozeMinutes"].as_i64())
                    .unwrap_or(15)
            };
            let ok = if on {
                post("/snooze", Some(serde_json::json!({ "minutes": minutes })))
            } else {
                post("/snooze/clear", None)
            };
            if !ok {
                // 引擎不在线: 开关立刻回弹, 状态行由轮询刷新为未推迟
                if let Some(ui) = weak.upgrade() {
                    ui.set_snooze_active(false);
                }
            }
        });
    }
    {
        let weak = weak.clone();
        ui.on_light_scheme_changed(move |idx| {
            let list = SCHEMES.lock().unwrap().clone();
            if let Some(scheme) = list.get(idx as usize) {
                if let Some(c) = CFG.lock().unwrap().as_mut() {
                    c["cursorLightScheme"] = serde_json::Value::from(scheme.clone());
                }
            }
            weak.upgrade().map(|u| u.set_light_idx(idx));
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    {
        let weak = weak.clone();
        ui.on_dark_scheme_changed(move |idx| {
            let list = SCHEMES.lock().unwrap().clone();
            if let Some(scheme) = list.get(idx as usize) {
                if let Some(c) = CFG.lock().unwrap().as_mut() {
                    c["cursorDarkScheme"] = serde_json::Value::from(scheme.clone());
                }
            }
            weak.upgrade().map(|u| u.set_dark_idx(idx));
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    {
        let weak = weak.clone();
        ui.on_save_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_loc_dirty() {
                apply_location(&ui);
                return;
            }
            let owned = CFG.lock().unwrap().clone().unwrap_or_default();
            save_all(weak.clone(), owned);
        });
    }
    ui.on_open_config_clicked(move || {
        let _ = std::process::Command::new("notepad.exe")
            .arg(crate::settings::config_path())
            .spawn();
    });

    // ---- 心跳轮询: /status → 界面属性 ----
    {
        let weak = weak.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(st) = get_json("/status") else {
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_engine_ok(false);
                    }
                });
                continue;
            };
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_engine_ok(true);
                ui.set_light(st["light"] == true);
                ui.set_next_when(st["nextWhen"].as_str().unwrap_or("").into());
                ui.set_next_light(st["nextLight"] == true);
                let point = st["locationResolved"].as_str().unwrap_or("");
                let loc = if point.is_empty() {
                    st["locationError"].as_str().unwrap_or("").to_owned()
                } else if st["usingCache"] == true {
                    format!("{point}（缓存）")
                } else {
                    point.to_owned()
                };
                ui.set_loc(loc.into());
                ui.set_sunrise_t(st["sunrise"].as_str().unwrap_or("").into());
                ui.set_sunset_t(st["sunset"].as_str().unwrap_or("").into());
                ui.set_snooze_active(st["snoozeActive"] == true);
                ui.set_snooze_until(st["snoozeUntil"].as_str().unwrap_or("").into());
                ui.set_snooze_remain_min(st["snoozeRemainMin"].as_i64().unwrap_or(0).to_string().into());
            });
        });
    }

    ui.run().unwrap();
}
