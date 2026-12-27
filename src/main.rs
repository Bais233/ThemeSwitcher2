// ThemeSwitcher2 引擎 — 托盘常驻, 按日出日落自动切换深浅色与鼠标指针
// 共享核心在 lib.rs(仪表盘二进制 src/bin/ui.rs 复用); 本文件只管托盘与心跳
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod resolver;
mod tray;

use chrono::{DateTime, Local};
use std::time::{Duration, Instant, SystemTime};
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoop};
use themeswitcher2::{controller, cursor, settings, sun, theme, ENGINE_STATE, SNOOZE_UNTIL};
use tray_icon::menu::MenuEvent;

// 单实例守卫: 控制接口端口被占 = 已有引擎在跑。
// 没有它的话第二个实例会在建托盘/事件循环时 panic, release 下 panic=abort 直接崩(0xc0000409),
// 用户看到的现象就是"双击打不开"。
fn engine_already_running() -> bool {
    std::net::TcpListener::bind(("127.0.0.1", controller::PORT)).is_err()
}

fn main() {
    // 单 exe 双模式: 无参 = 托盘引擎(常驻), --ui = 独立进程跑设置界面
    // 仍是两个进程: UI 崩溃不影响引擎, 引擎自启不弹窗
    if std::env::args().any(|a| a == "--ui") {
        themeswitcher2::ui::run();
        return;
    }
    // 已有引擎在跑: 打开设置界面并退出, 而不是崩掉让用户以为程序坏了
    if engine_already_running() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--ui").spawn();
        }
        return;
    }
    settings::init();
    cursor::capture_active_cursor();

    // 坐标立即生效，IP 和旧配置中的地名在后台解析，不阻塞托盘和设置界面。
    let s = settings::get();
    let mut location = resolver::Resolver::new(&s.location);
    if let Some(should) = sun::current_light_for(
        &location.point,
        s.sunrise_offset_min,
        s.sunset_offset_min,
        Local::now(),
    ) {
        if should != theme::sync_current_theme() {
            theme::set_theme(should);
        }
    }

    // 本机控制接口(仪表盘 UI 的数据源)
    std::thread::spawn(controller::serve);

    let event_loop = EventLoop::new();
    let (tray_obj, m) = tray::build();
    m.autostart.set_checked(theme::get_autostart());
    let menu_rx = MenuEvent::receiver();

    let mut next: Option<(DateTime<Local>, bool)> = None;
    let mut last_cfg = settings::timestamp();
    let mut last_text = String::new();
    // 最近一次真正写主题的时刻: 偏差纠正的节流基准, 避免与用户操作来回拉锯
    let mut last_set = Instant::now();

    event_loop.run(move |event, _, control_flow| {
        // 1 秒心跳
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(1));

        let Event::NewEvents(cause) = event else { return };
        if !matches!(
            cause,
            StartCause::Init | StartCause::ResumeTimeReached { .. }
        ) {
            return;
        }

        let now = Local::now();

        // 托盘菜单事件
        while let Ok(ev) = menu_rx.try_recv() {
            if ev.id() == m.to_light.id() {
                theme::set_theme(true);
                next = None;
                last_set = Instant::now();
            } else if ev.id() == m.to_dark.id() {
                theme::set_theme(false);
                next = None;
                last_set = Instant::now();
            } else if ev.id() == m.autostart.id() {
                let on = m.autostart.is_checked();
                theme::set_autostart(on);
                let mut s = settings::get();
                s.autostart = on;
                settings::set(s.clone());
                let _ = settings::save(&s);
            } else if ev.id() == m.settings_ui.id() {
                // 启动自身 --ui 模式(独立进程)
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--ui").spawn();
                }
            } else if ev.id() == m.open_config.id() {
                let _ = std::process::Command::new("notepad.exe")
                    .arg(settings::config_path())
                    .spawn();
            } else if ev.id() == m.reload.id() {
                last_cfg = SystemTime::UNIX_EPOCH; // 强制下面重读
            } else if ev.id() == m.quit.id() {
                let _ = tray_obj.set_visible(false);
                *control_flow = ControlFlow::Exit;
                return;
            }
        }
        if *control_flow == ControlFlow::Exit {
            return;
        }

        // 配置文件热重载(别的编辑器改了 ini 也能跟上); UI 的 reload 请求也在这里消费
        let mt = settings::timestamp();
        if controller::consume_reload() || mt != last_cfg {
            last_cfg = mt;
            settings::set(settings::load());
            cursor::invalidate_pack_cache(); // 装了新指针包后重扫, 不必重启程序
            next = None;
            m.autostart.set_checked(theme::get_autostart());
        }

        let s = settings::get();

        let location_changed = location.update(&s.location);
        if location_changed {
            next = None;
        }

        // 没有有效日出日落时暂停计划，避免把失败重试当作一次切深色的事件。
        if next.is_none() && !location.point.is_empty() {
            next = sun::next_event(
                &location.point, s.sunrise_offset_min, s.sunset_offset_min, now,
            ).ok();
        }

        // 到点切换(推迟中跳过: 错过的事件留在 next 里, 推迟到期后下一秒补课对齐)
        let snoozing = {
            let mut g = SNOOZE_UNTIL.lock().unwrap();
            match *g {
                Some(t) if Instant::now() < t => true,
                Some(_) => {
                    *g = None; // 过期清理
                    false
                }
                None => false,
            }
        };
        if let Some((when, light)) = next {
            if now >= when && !snoozing {
                theme::set_theme(light);
                next = None;
                last_set = Instant::now();
            }
        }

        // 跟随用户在系统设置里的手动修改
        let mut current_light = theme::sync_current_theme();

        // 持续校验: 当前主题与此刻应有的不符(手动改动/外部程序/休眠恢复)时纠正。
        // 到点切换只是"事件驱动", 光靠它会让错误状态一直持续到下一个日出/日落。
        // 5 秒节流避免与用户操作来回抖动; 推迟期间完全不动。
        if !snoozing {
            if let Some(should) =
                sun::current_light_for(&location.point, s.sunrise_offset_min, s.sunset_offset_min, now)
            {
                if should != current_light
                    && (location_changed || last_set.elapsed() >= Duration::from_secs(5))
                {
                    theme::set_theme(should);
                    current_light = should;
                    last_set = Instant::now();
                }
            }
        }

        // 状态行(仅变化时刷新, 避免菜单重绘闪烁)
        let mode = if current_light { "浅色模式" } else { "深色模式" };
        let next_txt = match next {
            Some((t, l)) => format!(
                "下次切换 {} → {}",
                t.format("%H:%M"),
                if l { "浅色" } else { "深色" }
            ),
            None => "下次切换 获取中…".to_string(),
        };
        let text = format!("{} · {}", mode, next_txt);
        if text != last_text {
            m.status.set_text(text.clone());
            last_text = text;
        }

        // 引擎状态同步给控制接口
        let (next_when, next_light) = match next {
            Some((t, l)) => (t.format("%H:%M").to_string(), l),
            None => (String::new(), false),
        };
        *ENGINE_STATE.write().unwrap() = controller::EngineStatus {
            light: current_light,
            next_when,
            next_light,
            location_resolved: location.point.clone(),
            location_error: location.error.clone(),
            using_cache: location.using_cache(),
        };
    });
}
