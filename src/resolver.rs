// 由托盘心跳持有。每次切换来源都会丢弃旧接收端，迟到的网络请求无法改写坐标或缓存。
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use themeswitcher2::{
    location::{self, Input},
    settings,
};

pub struct Resolver {
    source: String,
    pub point: String,
    pub error: String,
    pending: Option<Receiver<Result<String, String>>>,
    retry_at: Option<Instant>,
}

impl Resolver {
    pub fn new(source: &str) -> Self {
        let mut state = Self {
            source: source.trim().to_string(),
            point: String::new(),
            error: String::new(),
            pending: None,
            retry_at: None,
        };
        match location::parse(source) {
            Ok(Input::Coordinates(point)) => state.point = point,
            Ok(Input::Auto | Input::Place(_)) => {
                let file = settings::config_path().with_file_name("location.cache");
                if let Ok(data) = std::fs::read_to_string(file) {
                    state.point = cached_point(&data, &state.source).unwrap_or_default();
                }
                state.start_lookup();
            }
            Err(message) => state.error = message.into(),
        }
        state
    }

    fn start_lookup(&mut self) {
        let source = self.source.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.retry_at = None;
        self.error.clear();
        std::thread::spawn(move || {
            let answer = if source.is_empty() {
                location::detect_location()
            } else {
                location::geocode(&source)
            };
            let _ = tx.send(answer);
        });
    }

    // true 表示选择或坐标已变化，必须清除上一个地点的切换计划。
    pub fn update(&mut self, source: &str) -> bool {
        if self.source != source.trim() {
            *self = Self::new(source);
            return true;
        }
        if self.retry_at.is_some_and(|at| Instant::now() >= at) {
            self.start_lookup();
        }
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("定位中断".into()),
        };
        self.pending = None;
        match result {
            Ok(point) => {
                let file = settings::config_path().with_file_name("location.cache");
                let _ = std::fs::write(file, format!("{}\n{point}", self.source));
                self.point = point;
                true
            }
            Err(message) => {
                self.error = format!("{message}，稍后重试");
                self.retry_at = Some(Instant::now() + Duration::from_secs(120));
                false
            }
        }
    }

    pub fn using_cache(&self) -> bool {
        !self.point.is_empty() && (self.pending.is_some() || self.retry_at.is_some())
    }
}

fn cached_point(data: &str, source: &str) -> Option<String> {
    // 旧版只有一行坐标，无法确认来自哪个地名，只允许自动模式读取。
    let (key, value) = data.split_once('\n').unwrap_or(("", data));
    if key != source {
        return None;
    }
    match location::parse(value) {
        Ok(Input::Coordinates(point)) => Some(point),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_change_discards_an_earlier_ip_request() {
        let (tx, rx) = mpsc::channel();
        let mut state = Resolver {
            source: String::new(),
            point: "30,110".into(),
            error: String::new(),
            pending: Some(rx),
            retry_at: None,
        };
        assert!(state.update("45.75，126.65"));
        assert!(tx.send(Ok("0,0".into())).is_err());
        assert!(!state.update("45.75，126.65"));
        assert_eq!(state.point, "45.75,126.65");
        assert!(!state.using_cache());
        assert!(state.update("39.9,116.4"));
        assert_eq!(state.point, "39.9,116.4");
        assert!(state.update("99,0"));
        assert!(state.point.is_empty());
        assert!(!state.error.is_empty());
    }

    #[test]
    fn cache_is_validated_and_specific_to_the_location() {
        assert_eq!(cached_point("1,2", "").as_deref(), Some("1,2"));
        assert_eq!(cached_point("\n1,2", "").as_deref(), Some("1,2"));
        assert_eq!(cached_point("甲地\n1,2", "甲地").as_deref(), Some("1,2"));
        assert_eq!(cached_point("甲地\n1,2", "乙地"), None);
        assert_eq!(cached_point("甲地\n1,2", ""), None);
        assert_eq!(cached_point("1,2", "甲地"), None);
        assert_eq!(cached_point("91,100", ""), None);
    }
}
