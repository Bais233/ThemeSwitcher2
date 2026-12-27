// location.rs — IP 定位(ip-api.com, 备用 ipwho.is)与地名解析(Nominatim), 免费无 key
//
// 代理: 机器上若设了 HTTP(S)_PROXY 指向境外节点, ureq 会跟着走, IP 定位就会被识别成
// 代理出口所在国家(例如日本) -> 日出日落全按错误城市算。所以 **IP 定位必须直连**。
// 而 Nominatim 直连在国内常超时, **地名解析需要用代理**。两类请求分别选择。
const UA: &str = "ThemeSwitcher2/2.0 (github.com/Bais233/ThemeSwitcher2)";
const PROXY_VARS: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

fn do_get(url: &str) -> Result<String, String> {
    let resp = ureq::get(url)
        .set("User-Agent", UA)
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_string().map_err(|e| e.to_string())
}

// 走代理(沿用环境变量)
pub fn http_get(url: &str) -> Result<String, String> {
    do_get(url)
}

// 直连: 临时摘掉代理环境变量, 请求完立即恢复
fn http_get_direct(url: &str) -> Result<String, String> {
    let saved: Vec<(String, String)> = PROXY_VARS
        .iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| ((*k).to_string(), v)))
        .collect();
    for k in PROXY_VARS {
        std::env::remove_var(k);
    }
    let r = do_get(url);
    for (k, v) in saved {
        std::env::set_var(k, v);
    }
    r
}

fn shorten(s: &str) -> String {
    s.chars().take(120).collect()
}

pub fn detect_location() -> Result<String, String> {
    let mut errs: Vec<String> = Vec::new();

    // 1) ip-api(直连)
    match http_get_direct("http://ip-api.com/json/?fields=status,lat,lon") {
        Ok(json) if json.contains("\"status\":\"success\"") => {
            if let (Ok(lat), Ok(lon)) = (json_num(&json, "lat"), json_num(&json, "lon")) {
                return Ok(format!("{},{}", lat, lon));
            }
            errs.push("ip-api: 缺少 lat/lon".into());
        }
        Ok(json) => errs.push(format!("ip-api: {}", shorten(&json))),
        Err(e) => errs.push(format!("ip-api: {}", e)),
    }

    // 2) ipwho.is(直连, 备用)
    match http_get_direct("https://ipwho.is/") {
        Ok(json) if json.contains("\"success\":true") => {
            if let (Ok(lat), Ok(lon)) = (json_num(&json, "latitude"), json_num(&json, "longitude")) {
                return Ok(format!("{},{}", lat, lon));
            }
            errs.push("ipwho.is: 缺少经纬度".into());
        }
        Ok(json) => errs.push(format!("ipwho.is: {}", shorten(&json))),
        Err(e) => errs.push(format!("ipwho.is: {}", e)),
    }

    Err(errs.join("; "))
}

pub fn geocode(place: &str) -> Result<String, String> {
    let url = format!(
        "https://nominatim.openstreetmap.org/search?format=json&limit=1&q={}",
        urlencode(place)
    );
    // 优先走代理(国内直连常超时), 代理不通时再试直连
    let json = match http_get(&url) {
        Ok(j) => j,
        Err(_) => http_get_direct(&url)?,
    };
    if json.len() < 5 {
        return Err(format!("place not found: {}", place));
    }
    Ok(format!("{},{}", json_num(&json, "lat")?, json_num(&json, "lon")?))
}

// 极简 JSON 字段提取(兼容数字与带引号的字符串/日期), 移植自 C# 版 JsonNum
pub fn json_num(json: &str, field: &str) -> Result<String, String> {
    let pat = format!("\"{}\"", field);
    let mut i = json.find(&pat).ok_or_else(|| format!("field not found: {}", field))?;
    let bytes = json.as_bytes();
    i += pat.len();
    while i < bytes.len() && bytes[i] != b':' {
        i += 1;
    }
    i += 1;
    while i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b' ') {
        i += 1;
    }
    let start = i;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric()
            || bytes[i] == b'-'
            || bytes[i] == b'.'
            || bytes[i] == b'+'
            || bytes[i] == b':')
    {
        i += 1;
    }
    let mut end = i;
    while end > start && bytes[end - 1] == b'"' {
        end -= 1;
    }
    Ok(json[start..end].to_string())
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
