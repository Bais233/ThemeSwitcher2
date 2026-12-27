// sun.rs — 日出日落本地计算(NOAA 天文算法, 精度约 1 分钟, 不依赖网络)
// 与 sunrise-sunset.org 同一套公式; 时区按系统本地时区换算
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, Utc};

pub fn get_sun_event(latlon: &str, sunrise: bool, day_offset: i64) -> Result<DateTime<Local>, String> {
    let date = Local::now().date_naive() + chrono::Duration::days(day_offset);
    compute_sun_event_local(latlon, sunrise, date).ok_or_else(|| format!("sun calc failed: {}", latlon))
}

fn compute_sun_event_local(latlon: &str, sunrise: bool, date: NaiveDate) -> Option<DateTime<Local>> {
    let (lat_s, lon_s) = latlon.split_once(',')?;
    let lat: f64 = lat_s.trim().parse().ok()?;
    let lon: f64 = lon_s.trim().parse().ok()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }

    let n = date.ordinal() as f64;
    let lng_hour = lon / 15.0;
    let t = if sunrise {
        n + (6.0 - lng_hour) / 24.0
    } else {
        n + (18.0 - lng_hour) / 24.0
    };

    // 太阳真黄经
    let m = 0.9856 * t - 3.289;
    let l = norm360(m + 1.916 * sin_d(m) + 0.020 * sin_d(2.0 * m) + 282.634);

    // 赤经(修正象限), 转小时
    let mut ra = atan_d(0.91764 * tan_d(l));
    ra += f64::floor(l / 90.0) * 90.0 - f64::floor(ra / 90.0) * 90.0;
    ra /= 15.0;

    // 太阳赤纬
    let sin_dec = 0.39782 * sin_d(l);
    let cos_dec = f64::cos(f64::asin(sin_dec));

    // 时角(天顶距 90.833° 含大气折射)
    let rad = std::f64::consts::PI / 180.0;
    let cos_h = (cos_d(90.833) - sin_dec * f64::sin(lat * rad)) / (cos_dec * f64::cos(lat * rad));
    if !(-1.0..=1.0).contains(&cos_h) {
        return None; // 极昼/极夜
    }
    let mut h = if sunrise { 360.0 - acos_d(cos_h) } else { acos_d(cos_h) };
    h /= 15.0;

    let ut_hours = h + ra - 0.06571 * t - 6.622 - lng_hour;
    let utc_ndt: NaiveDateTime =
        date.and_hms_opt(0, 0, 0)? + chrono::Duration::minutes((ut_hours * 60.0).round() as i64);
    let dt_utc = DateTime::<Utc>::from_naive_utc_and_offset(utc_ndt, Utc);
    // 自选城市可能位于另一时区。按电脑的本地日历对齐，前一天和后一天都要校正。
    let local = dt_utc.with_timezone(&Local);
    let correction = date.signed_duration_since(local.date_naive());
    Some((dt_utc + correction).with_timezone(&Local))
}

// 按电脑时间排列事件。远处城市可能先日落后日出，用户偏移也可能把事件推到相邻日期。
fn events(
    latlon: &str,
    rise_off: i64,
    set_off: i64,
    date: NaiveDate,
) -> impl Iterator<Item = (DateTime<Local>, bool)> + '_ {
    (-1..=1).flat_map(move |day| {
        let target = date + chrono::Duration::days(day);
        [(true, rise_off), (false, set_off)].into_iter().filter_map(move |(light, offset)| {
            let time = compute_sun_event_local(latlon, light, target)?;
            Some((time + chrono::Duration::minutes(offset), light))
        })
    })
}

pub fn next_event(
    latlon: &str,
    rise_off: i64,
    set_off: i64,
    now: DateTime<Local>,
) -> Result<(DateTime<Local>, bool), String> {
    events(latlon, rise_off, set_off, now.date_naive())
        .filter(|(time, _)| *time > now)
        .min_by_key(|(time, _)| *time)
        .ok_or_else(|| "no sun data".into())
}

pub fn current_light_for(latlon: &str, rise_off: i64, set_off: i64, now: DateTime<Local>) -> Option<bool> {
    events(latlon, rise_off, set_off, now.date_naive())
        .filter(|(time, _)| *time <= now)
        .max_by_key(|(time, _)| *time)
        .map(|(_, light)| light)
}

fn sin_d(deg: f64) -> f64 {
    deg.to_radians().sin()
}
fn cos_d(deg: f64) -> f64 {
    deg.to_radians().cos()
}
fn tan_d(deg: f64) -> f64 {
    deg.to_radians().tan()
}
fn acos_d(v: f64) -> f64 {
    v.clamp(-1.0, 1.0).acos() * 180.0 / std::f64::consts::PI
}
fn atan_d(v: f64) -> f64 {
    v.atan() * 180.0 / std::f64::consts::PI
}
fn norm360(v: f64) -> f64 {
    let r = v % 360.0;
    if r < 0.0 {
        r + 360.0
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 回归: 东经日落曾回退到前一日(同 HH:MM 难察觉), 致当天日落漏切
    #[test]
    fn sunset_lands_on_target_local_date() {
        let t = get_sun_event("45.75,126.65", false, 0).unwrap();
        assert_eq!(t.date_naive(), Local::now().date_naive());
    }

    #[test]
    fn sunrise_lands_on_target_local_date() {
        let t = get_sun_event("45.75,126.65", true, 0).unwrap();
        assert_eq!(t.date_naive(), Local::now().date_naive());
    }
    #[test]
    fn remote_city_can_have_sunset_before_sunrise_on_the_computer() {
        use chrono::TimeZone;
        let start = Local.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap();
        // 选择太阳正午在本机午夜附近的经度，测试不依赖开发机的时区。
        let lon = (start.offset().local_minus_utc() as f64 / 240.0).rem_euclid(360.0) - 180.0;
        let point = format!("0,{lon}");
        let rise = compute_sun_event_local(&point, true, start.date_naive()).unwrap();
        let set = compute_sun_event_local(&point, false, start.date_naive()).unwrap();
        assert_eq!(start.date_naive(), rise.date_naive());
        assert_eq!(start.date_naive(), set.date_naive());
        assert!(set < rise);
        assert_eq!(current_light_for(&point, 0, 0, start), Some(true));
        assert_eq!(next_event(&point, 0, 0, start), Ok((set, false)));
        assert_eq!(current_light_for(&point, 0, 0, set), Some(false));
        assert_eq!(next_event(&point, 0, 0, set), Ok((rise, true)));
        assert_eq!(current_light_for(&point, 0, 0, rise), Some(true));
    }
}
