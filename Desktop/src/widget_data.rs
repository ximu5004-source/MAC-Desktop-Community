use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
#[path = "widget_data/http.rs"]
mod http;
pub(crate) use http::LyricService;

#[derive(Clone, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Returns the month as Monday-first weeks, with zeroes for days outside the month.
pub fn calendar(year: i32, month: u32) -> Vec<[u8; 7]> {
    if year < 1 || !(1..=12).contains(&month) {
        return Vec::new();
    }

    let day_count = days_in_month(year, month);
    let start = weekday_of_first(year, month);
    let mut weeks = Vec::with_capacity((start + usize::from(day_count)).div_ceil(7));
    let mut week = [0; 7];

    for day in 1..=day_count {
        let position = start + usize::from(day) - 1;
        let weekday = position % 7;
        week[weekday] = day;
        if weekday == 6 {
            weeks.push(week);
            week = [0; 7];
        }
    }

    if week.iter().any(|day| *day != 0) {
        weeks.push(week);
    }

    weeks
}

fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn weekday_of_first(year: i32, month: u32) -> usize {
    let prior_year = i64::from(year) - 1;
    let days_before_year = 365 * prior_year + prior_year / 4 - prior_year / 100 + prior_year / 400;
    let days_before_month: i64 = (1..month)
        .map(|month| i64::from(days_in_month(year, month)))
        .sum();

    // 0001-01-01 was a Monday, so the day offset is already Monday-first.
    ((days_before_year + days_before_month).rem_euclid(7)) as usize
}

/// Looks up up to six places from Open-Meteo's geocoding API.
pub fn search(query: &str) -> Result<Vec<Place>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("请输入城市名称".into());
    }
    if query.chars().count() > 100 {
        return Err("城市名称过长，请缩短后重试".into());
    }

    let path = format!(
        "/v1/search?format=json&count=6&language=zh&name={}",
        percent_encode(query)
    );
    let data = http::get(&path, http::Service::Cities)?;
    parse_places(&data)
}

/// Retrieves current conditions and today's high and low temperatures.
pub fn forecast(lat: f64, lon: f64) -> Result<Value, String> {
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err("latitude is outside the valid range".to_owned());
    }
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err("longitude is outside the valid range".to_owned());
    }

    let path = format!(
        "/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day&hourly=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=2&timezone=auto"
    );
    let data = http::get(&path, http::Service::Forecast)?;
    parse_forecast(&data)
}

fn parse_places(data: &Value) -> Result<Vec<Place>, String> {
    let rows = match data.get("results") {
        Some(Value::Array(rows)) => rows,
        None if data.is_object() && data["error"] != true => return Ok(Vec::new()),
        _ => return Err("城市查询服务返回的数据异常，请重试".into()),
    };

    let mut places = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(lat) = row.get("latitude").and_then(finite_number) else {
            continue;
        };
        let Some(lon) = row.get("longitude").and_then(finite_number) else {
            continue;
        };
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            continue;
        }

        let Some(name) = row["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let mut labels = vec![name];
        for key in ["admin1", "admin2", "country"] {
            if let Some(label) = row.get(key).and_then(Value::as_str).map(str::trim)
                && !label.is_empty()
                && !labels.contains(&label)
                && label.strip_suffix('市') != Some(name)
            {
                labels.push(label);
            }
        }
        if places.iter().any(|p: &Place| p.lat == lat && p.lon == lon) {
            continue;
        }
        places.push(Place {
            name: labels.join(" · "),
            lat,
            lon,
        });
    }

    let ambiguous: Vec<_> = places
        .iter()
        .map(|p| places.iter().filter(|other| other.name == p.name).count() > 1)
        .collect();
    for (place, duplicate) in places.iter_mut().zip(ambiguous) {
        if duplicate {
            place
                .name
                .push_str(&format!(" · {:.3}°, {:.3}°", place.lat, place.lon));
        }
    }
    Ok(places)
}

fn parse_forecast(data: &Value) -> Result<Value, String> {
    let current = data
        .get("current")
        .and_then(Value::as_object)
        .ok_or_else(|| "forecast current data is missing".to_owned())?;
    let daily = data
        .get("daily")
        .and_then(Value::as_object)
        .ok_or_else(|| "forecast daily data is missing".to_owned())?;

    let temperature = measurement(current.get("temperature_2m"), "temperature_2m")?;
    let weather_code = measurement(current.get("weather_code"), "weather_code")?;
    if weather_code.fract() != 0.0
        || weather_code < f64::from(i32::MIN)
        || weather_code > f64::from(i32::MAX)
    {
        return Err("weather_code is not a valid integer".to_owned());
    }

    let high = measurement(
        daily
            .get("temperature_2m_max")
            .and_then(Value::as_array)
            .and_then(|values| values.first()),
        "temperature_2m_max[0]",
    )?;
    let low = measurement(
        daily
            .get("temperature_2m_min")
            .and_then(Value::as_array)
            .and_then(|values| values.first()),
        "temperature_2m_min[0]",
    )?;

    let fetched_utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("UTC timestamp conversion failed: {error}"))?
        .as_secs();
    let fetched_utc = i64::try_from(fetched_utc)
        .map_err(|error| format!("UTC timestamp conversion failed: {error}"))?;

    let mut hours = Vec::new();
    let hourly = &data["hourly"];
    if let (Some(time), Some(times)) = (data["current"]["time"].as_str(), hourly["time"].as_array())
    {
        for (i, item) in times.iter().enumerate() {
            let Some(next) = item.as_str().filter(|s| *s > time) else {
                continue;
            };
            let Some(hour) = next
                .get(11..13)
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|h| *h < 24)
            else {
                continue;
            };
            let Some(temp) = hourly["temperature_2m"][i].as_f64() else {
                continue;
            };
            let Some(code) = hourly["weather_code"][i].as_i64() else {
                continue;
            };
            hours.push(
                json!({"hour":hour,"temperature":temp,"code":code,"night":hourly["is_day"][i]==0}),
            );
            if hours.len() == 6 {
                break;
            }
        }
    }
    Ok(json!({
        "night":data["current"]["is_day"]==0,
        "hours":hours,
        "temperature": temperature,
        "code": weather_code as i32,
        "high": high,
        "low": low,
        "fetchedUtc": fetched_utc,
    }))
}

fn measurement(value: Option<&Value>, field: &str) -> Result<f64, String> {
    value
        .and_then(finite_number)
        .ok_or_else(|| format!("{field} is missing or is not a finite number"))
}

fn finite_number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.is_finite())
}

pub(crate) fn lyric_search(title: &str, artist: &str) -> Option<Value> {
    let path = format!(
        "/api/search?track_name={}&artist_name={}",
        percent_encode(title),
        percent_encode(artist)
    );
    LyricService::Lrclib.get(&path)
}

pub(crate) fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            use std::fmt::Write as _;
            write!(&mut encoded, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::{calendar, parse_forecast, parse_places, percent_encode};
    use serde_json::json;

    #[test]
    fn calendar_is_monday_first_and_pads_outside_days_with_zero() {
        assert_eq!(calendar(2024, 1)[0], [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(calendar(2024, 2)[0], [0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(
            calendar(2024, 2).last().unwrap(),
            &[26, 27, 28, 29, 0, 0, 0]
        );
        assert!(calendar(2024, 0).is_empty());
        assert!(calendar(0, 1).is_empty());
    }

    #[test]
    fn calendar_handles_gregorian_leap_year_rules() {
        assert_eq!(
            calendar(2000, 2)
                .iter()
                .flatten()
                .filter(|day| **day > 0)
                .count(),
            29
        );
        assert_eq!(
            calendar(1900, 2)
                .iter()
                .flatten()
                .filter(|day| **day > 0)
                .count(),
            28
        );
    }

    #[test]
    fn search_result_parsing_filters_invalid_coordinates_and_deduplicates_labels() {
        let data = json!({
            "results": [
                {"name":"北京","admin1":"北京","country":"中国","latitude":39.9,"longitude":116.4},
                {"name":"Invalid","latitude":91.0,"longitude":0.0},
                {"name":"Missing","latitude":10.0,"longitude":"20"}
            ]
        });

        let places = parse_places(&data).unwrap();
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].name, "北京 · 中国");
        assert_eq!(places[0].lat, 39.9);
        assert_eq!(places[0].lon, 116.4);
    }

    #[test]
    fn distinguishes_cities_with_the_same_chinese_name() {
        let rows = json!({"results":[
            {"name":"金华","admin1":"浙江","admin2":"金华市","country":"中国","latitude":29.10678,"longitude":119.64421},
            {"name":"金华","admin1":"四川","admin2":"成都市","country":"中国","latitude":30.38,"longitude":103.88},
            {"name":"金华","admin1":"重庆市","admin2":"重庆市","country":"中国","latitude":31.25,"longitude":108.47},
            {"name":"金华","admin1":"重庆市","admin2":"重庆市","country":"中国","latitude":29.2,"longitude":106.35},
            {"name":"金华","admin1":"重庆市","country":"中国","latitude":29.2,"longitude":106.35},
            {"name":"","latitude":32,"longitude":112}
        ]});
        let places = parse_places(&rows).unwrap();
        assert_eq!(places.len(), 4);
        assert_eq!(places[0].name, "金华 · 浙江 · 中国");
        assert_eq!(places[1].name, "金华 · 四川 · 成都市 · 中国");
        assert_ne!(places[2].name, places[3].name);
        assert!(parse_places(&json!({"results":false})).is_err());
        assert!(
            parse_places(&json!({"generationtime_ms":0.4}))
                .unwrap()
                .is_empty()
        );
        assert_eq!(percent_encode("金华"), "%E9%87%91%E5%8D%8E");
    }
    #[test]
    fn forecast_parsing_validates_measurements_and_shapes_output() {
        let data = json!({
            "current": {"temperature_2m": 12, "weather_code": 3},
            "daily": {"temperature_2m_max": [14], "temperature_2m_min": [8]}
        });

        let forecast = parse_forecast(&data).unwrap();
        assert_eq!(forecast["temperature"], 12.0);
        assert_eq!(forecast["code"], 3);
        assert_eq!(forecast["high"], 14.0);
        assert_eq!(forecast["low"], 8.0);
        assert!(forecast["fetchedUtc"].as_i64().is_some());

        let invalid = json!({
            "current": {"temperature_2m": null, "weather_code": 3},
            "daily": {"temperature_2m_max": [14], "temperature_2m_min": [8]}
        });
        assert!(parse_forecast(&invalid).is_err());
    }

    #[test]
    fn hourly_forecast_uses_city_time_across_midnight() {
        let data = json!({
           "current":{"time":"2026-12-14T23:45","temperature_2m":6,"weather_code":2,"is_day":0},
           "daily":{"temperature_2m_min":[3],"temperature_2m_max":[9]},
           "hourly":{"time":["2026-12-14T23:00","2026-12-15T00:00","2026-12-15T01:00"],
              "temperature_2m":[6,5,null],"weather_code":[2,3,1],"is_day":[0,0,0]}
        });
        let parsed = parse_forecast(&data).unwrap();
        assert_eq!(parsed["night"], true);
        assert_eq!(
            parsed["hours"],
            json!([{"hour":0,"temperature":5.0,"code":3,"night":true}])
        );
    }
    #[test]
    fn query_escaping_encodes_utf8_and_reserved_characters() {
        assert_eq!(percent_encode("北 京+?"), "%E5%8C%97%20%E4%BA%AC%2B%3F");
        assert_eq!(percent_encode("a-z_09.~"), "a-z_09.~");
    }
}
