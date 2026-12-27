// IP 定位直连，避免把代理出口当作用户的位置。地名搜索允许使用系统代理。
use serde::Deserialize;
use std::time::Duration;

const UA: &str = "ThemeSwitcher2/2.0 (github.com/Bais233/ThemeSwitcher2)";

#[derive(Debug, PartialEq)]
pub enum Input {
    Auto,
    Coordinates(String),
    Place(String),
}

// UI、配置热重载、网络结果及缓存共用同一套校验。中文逗号也可分隔坐标。
pub fn parse(input: &str) -> Result<Input, &'static str> {
    let value = input.trim();
    if value.is_empty() {
        return Ok(Input::Auto);
    }
    if value.contains(char::is_control) || value.chars().count() > 256 {
        return Err("请缩短地名并去掉换行符");
    }
    let normalized = value.replace('，', ",");
    if let Some((lat, lon)) = normalized.split_once(',') {
        if lat.trim().parse::<f64>().is_ok() || lon.trim().parse::<f64>().is_ok() {
            return coordinates(lat, lon).map(Input::Coordinates);
        }
    }
    if value.parse::<f64>().is_ok() || !value.chars().any(char::is_alphabetic) {
        return Err("请输入城市名，或用逗号分隔纬度和经度");
    }
    Ok(Input::Place(value.to_owned()))
}

fn coordinates(lat: &str, lon: &str) -> Result<String, &'static str> {
    let lat = lat.trim().parse::<f64>().map_err(|_| "纬度必须是数字")?;
    let lon = lon.trim().parse::<f64>().map_err(|_| "经度必须是数字")?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err("纬度范围为 -90 到 90，经度范围为 -180 到 180");
    }
    Ok(format!("{lat},{lon}"))
}

fn get(url: &str, use_proxy: bool) -> Result<String, String> {
    // 各个请求独立设置代理，后台 IP 请求不会改动整个进程的环境变量。
    let request = |proxy| {
        ureq::AgentBuilder::new()
            .try_proxy_from_env(proxy)
            .timeout(Duration::from_secs(10))
            .build()
            .get(url)
            .set("User-Agent", UA)
            .call()
    };
    let response = match request(use_proxy) {
        // 仅在代理连接失败时切换到直连，不重复提交被服务端拒绝的查询。
        Err(ureq::Error::Transport(_)) if use_proxy => request(false),
        result => result,
    }
    .map_err(|e| e.to_string())?;
    response.into_string().map_err(|e| e.to_string())
}

fn ip_point(body: &str) -> Option<String> {
    let data: serde_json::Value = serde_json::from_str(body).ok()?;
    let (lat, lon) = if data["status"] == "success" {
        ("lat", "lon")
    } else if data["success"] == true {
        ("latitude", "longitude")
    } else {
        return None;
    };
    let value = |key: &str| {
        data[key]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| data[key].to_string())
    };
    coordinates(&value(lat), &value(lon)).ok()
}

pub fn detect_location() -> Result<String, String> {
    for url in [
        "http://ip-api.com/json/?fields=status,lat,lon",
        "https://ipwho.is/",
    ] {
        if let Some(point) = get(url, false).ok().and_then(|body| ip_point(&body)) {
            return Ok(point);
        }
    }
    Err("IP 定位失败".into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub point: String,
}

#[derive(Deserialize)]
struct SearchResult {
    display_name: String,
    lat: String,
    lon: String,
}

fn parse_places(body: &str) -> Result<Vec<Place>, String> {
    let rows: Vec<SearchResult> =
        serde_json::from_str(body).map_err(|_| "地名服务返回异常，请稍后重试")?;
    let mut places = Vec::new();
    for row in rows {
        let name = row.display_name.trim();
        if name.is_empty() || name.contains(char::is_control) {
            continue;
        }
        if let Ok(point) = coordinates(&row.lat, &row.lon) {
            places.push(Place {
                name: name.into(),
                point,
            });
        }
    }
    if places.is_empty() {
        return Err("未找到地点，请加上省市或输入纬度,经度".into());
    }
    Ok(places)
}

// 仅在用户提交地名或读取旧版地名配置时查询，不发送逐字输入。
pub fn search(place: &str) -> Result<Vec<Place>, String> {
    let url = format!(
        "https://nominatim.openstreetmap.org/search?format=json&limit=5&accept-language=zh-CN&q={}",
        urlencode(place)
    );
    let body = get(&url, true).map_err(|_| "无法连接地名服务，请重试或直接输入坐标")?;
    parse_places(&body)
}

// 兼容旧配置中直接填写的地名。
pub fn geocode(place: &str) -> Result<String, String> {
    search(place).map(|mut list| list.remove(0).point)
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ip_sources_accept_only_successful_valid_points() {
        assert_eq!(
            ip_point(r#"{"status":"success","lat":12.5,"lon":34}"#).as_deref(),
            Some("12.5,34")
        );
        assert_eq!(
            ip_point(r#"{"success":true,"latitude":"-4","longitude":"5"}"#).as_deref(),
            Some("-4,5")
        );
        assert_eq!(ip_point(r#"{"status":"fail","lat":1,"lon":2}"#), None);
        assert_eq!(
            ip_point(r#"{"success":true,"latitude":45,"longitude":181}"#),
            None
        );
    }

    #[test]
    fn distinguishes_auto_places_and_offline_coordinates() {
        assert_eq!(parse("  "), Ok(Input::Auto));
        for name in ["哈尔滨", "Paris, France", "西安，陕西"] {
            assert_eq!(parse(name), Ok(Input::Place(name.into())));
        }
        assert_eq!(
            parse(" 39.90， 116.40 "),
            Ok(Input::Coordinates("39.9,116.4".into()))
        );
        assert_eq!(parse("-90,180"), Ok(Input::Coordinates("-90,180".into())));
        assert_eq!(parse("0,0"), Ok(Input::Coordinates("0,0".into())));
    }

    #[test]
    fn invalid_coordinates_do_not_become_place_searches() {
        for bad in [
            "91,120", "0,-181", "NaN,0", "0,inf", "12,", "12", "22,3,4", "12,bad", "1 2", "a\nb",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn search_preserves_distinct_matches_and_filters_invalid_results() {
        let rows = r#"[
            {"lat":"12","lon":"34","display_name":"同名镇, 甲省"},
            {"lat":"200","lon":"34","display_name":"超出范围"},
            {"lat":"12","lon":"34","display_name":"错误\n内容"},
            {"lat":"-10.5","lon":"0","display_name":"同名镇, 乙省"}
        ]"#;
        let places = parse_places(rows).unwrap();
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].point, "12,34");
        assert_eq!(places[1].point, "-10.5,0");
        assert_eq!(places[1].name, "同名镇, 乙省");
        assert!(parse_places("[]").is_err());
        assert!(parse_places("invalid").is_err());
    }
}
