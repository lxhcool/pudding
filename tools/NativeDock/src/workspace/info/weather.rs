use super::{Value, request};

fn preset_coordinates(city: &str) -> Option<[f64; 2]> {
    Some(match city.trim_end_matches('市') {
        "厦门" => [24.4798, 118.0819],
        "北京" => [39.9042, 116.4074],
        "上海" => [31.2304, 121.4737],
        "广州" => [23.1291, 113.2644],
        "深圳" => [22.5431, 114.0579],
        "杭州" => [30.2741, 120.1551],
        "成都" => [30.5728, 104.0668],
        "重庆" => [29.5630, 106.5516],
        "武汉" => [30.5928, 114.3055],
        "南京" => [32.0603, 118.7969],
        "西安" => [34.3416, 108.9398],
        "长沙" => [28.2282, 112.9388],
        "苏州" => [31.2989, 120.5853],
        "天津" => [39.0842, 117.2009],
        "郑州" => [34.7466, 113.6253],
        "青岛" => [36.0671, 120.3826],
        "福州" => [26.0745, 119.2965],
        "泉州" => [24.8741, 118.6757],
        "昆明" => [25.0453, 102.7097],
        "贵阳" => [26.6470, 106.6302],
        "南宁" => [22.8170, 108.3665],
        "海口" => [20.0440, 110.1999],
        "三亚" => [18.2528, 109.5119],
        "合肥" => [31.8206, 117.2272],
        "南昌" => [28.6829, 115.8579],
        "济南" => [36.6512, 117.1201],
        "沈阳" => [41.8057, 123.4315],
        "大连" => [38.9140, 121.6147],
        "哈尔滨" => [45.8038, 126.5350],
        "长春" => [43.8171, 125.3235],
        "石家庄" => [38.0428, 114.5149],
        "太原" => [37.8706, 112.5489],
        "呼和浩特" => [40.8427, 111.7492],
        "兰州" => [36.0611, 103.8343],
        "乌鲁木齐" => [43.8256, 87.6168],
        "银川" => [38.4872, 106.2309],
        "西宁" => [36.6171, 101.7782],
        "拉萨" => [29.6525, 91.1721],
        "香港" => [22.3193, 114.1694],
        "澳门" => [22.1987, 113.5439],
        "台北" => [25.0330, 121.5654],
        "东京" => [35.6762, 139.6503],
        "伦敦" => [51.5074, -0.1278],
        "纽约" => [40.7128, -74.0060],
        "新加坡" => [1.3521, 103.8198],
        "巴黎" => [48.8566, 2.3522],
        _ => return None,
    })
}

pub(super) fn alternate_city(city: &str) -> Option<String> {
    if !city.chars().all(|ch| ('一'..='龥').contains(&ch)) {
        return None;
    }
    Some(
        city.strip_suffix('市')
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{city}市")),
    )
}
fn locate(city: &str) -> Option<[f64; 2]> {
    preset_coordinates(city).or_else(|| search_cities(city).first().map(|c| c.coordinates))
}

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub region: String,
    pub coordinates: [f64; 2],
}

fn cities(data: &Value) -> Vec<City> {
    data["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let name = row["name"].as_str()?.trim();
            let lat = row["latitude"].as_f64()?;
            let lon = row["longitude"].as_f64()?;
            if name.is_empty() || lat.abs() > 90. || lon.abs() > 180. {
                return None;
            }
            let mut regions = vec![];
            for field in ["admin1", "country"] {
                if let Some(part) = row[field].as_str()
                    && !part.is_empty()
                    && part != name
                    && !regions.contains(&part)
                {
                    regions.push(part);
                }
            }
            Some(City {
                name: name.to_owned(),
                region: regions.join(" · "),
                coordinates: [lat, lon],
            })
        })
        .take(8)
        .collect()
}

pub fn search_cities(query: &str) -> Vec<City> {
    let query = query.trim();
    if query.is_empty() || query.len() > 256 {
        return Vec::new();
    }
    let alternate = alternate_city(query);
    for text in [Some(query), alternate.as_deref()].into_iter().flatten() {
        let encoded = super::providers::percent_encode(text);
        let Some(response) = request(&format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=8&language=zh"
        )) else {
            break;
        };
        let list = cities(&response);
        if !list.is_empty() {
            return list;
        }
    }
    preset_coordinates(query)
        .map(|coordinates| City {
            name: query.trim_end_matches('市').to_owned(),
            region: String::new(),
            coordinates,
        })
        .into_iter()
        .collect()
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Outlook {
    pub wind: String,
    pub aqi: String,
    pub humidity: String,
    pub night: bool,
    pub hours: Vec<(String, i16, u8)>,
    pub days: Vec<(String, i16, i16, u8)>,
}
impl Outlook {
    pub(super) fn read(data: &Value) -> Self {
        let cur = &data["current"];
        let mut out = Self {
            night: cur["is_day"].as_u64() == Some(0),
            humidity: cur["relative_humidity_2m"]
                .as_f64()
                .map(|n| format!("{n:.0}%"))
                .unwrap_or_default(),
            ..Default::default()
        };
        if let (Some(dir), Some(speed)) = (
            cur["wind_direction_10m"].as_f64(),
            cur["wind_speed_10m"].as_f64(),
        ) {
            let direction = ["北", "东北", "东", "东南", "南", "西南", "西", "西北"]
                [(dir / 45.).round() as usize % 8];
            let level = match speed {
                n if n < 6. => "1级",
                n if n <= 11. => "2级",
                n if n <= 19. => "3级",
                n if n <= 28. => "4级",
                n if n <= 38. => "5级",
                n if n <= 49. => "6级",
                _ => "7级+",
            };
            out.wind = format!("{direction}风 {level}");
        }
        let stamp = data["current"]["time"].as_str().unwrap_or_default();
        let hourly = &data["hourly"];
        let daily = &data["daily"];
        let temperature = |v: &Value| v.as_f64().map(|x| x.round() as i16);
        if let Some(times) = hourly["time"].as_array() {
            out.hours = times
                .iter()
                .enumerate()
                .filter_map(|(i, time)| {
                    let time = time.as_str()?;
                    if time <= stamp {
                        return None;
                    }
                    Some((
                        time.get(11..16)?.to_owned(),
                        temperature(&hourly["temperature_2m"][i])?,
                        hourly["weather_code"][i].as_u64()? as u8,
                    ))
                })
                .take(6)
                .collect();
        }
        if let Some(times) = daily["time"].as_array() {
            out.days = times
                .iter()
                .enumerate()
                .take(5)
                .filter_map(|(i, time)| {
                    let day = match i {
                        0 => "今天".into(),
                        1 => "明天".into(),
                        _ => time.as_str()?.get(5..10)?.replace('-', "/"),
                    };
                    Some((
                        day,
                        temperature(&daily["temperature_2m_min"][i])?,
                        temperature(&daily["temperature_2m_max"][i])?,
                        daily["weather_code"][i].as_u64()? as u8,
                    ))
                })
                .collect();
        }
        out
    }
}

pub fn condition(code: u8) -> &'static str {
    match code {
        0 => "晴",
        1 | 2 => "多云",
        3 => "阴",
        45 | 48 => "雾",
        51 | 53 | 55 => "细雨",
        56 | 57 => "冻雨",
        61 | 63 | 65 => "雨",
        66 | 67 => "冰雨",
        71 | 73 | 75 | 77 => "雪",
        80..=82 => "阵雨",
        85 | 86 => "阵雪",
        95 | 96 | 99 => "雷阵雨",
        _ => "—",
    }
}

fn air_quality(data: &Value) -> String {
    if let Some(value) = data["current"]["us_aqi"].as_f64() {
        let quality = match value.round() as u32 {
            0..=50 => "优",
            51..=100 => "良",
            101..=150 => "轻度",
            151..=200 => "中度",
            _ => "重度",
        };
        format!("{quality} {value:.0}")
    } else if let Some(value) = data["current"]["pm2_5"].as_f64() {
        format!("PM2.5 {value:.0}")
    } else {
        String::new()
    }
}

pub(super) fn weather(
    city: &str,
    coordinates: Option<[f64; 2]>,
    auto: bool,
) -> Option<(String, Outlook)> {
    let (city, [lat, lon]) = if auto {
        let geo = request("https://ipwho.is/?lang=zh-CN")?;
        if geo["success"].as_bool() != Some(true) {
            return None;
        }
        (
            geo["city"].as_str()?.trim_end_matches('市').to_owned(),
            [geo["latitude"].as_f64()?, geo["longitude"].as_f64()?],
        )
    } else {
        (city.to_owned(), coordinates.or_else(|| locate(city))?)
    };
    if lat.abs() > 90. || lon.abs() > 180. {
        return None;
    }
    let query = format!("latitude={lat}&longitude={lon}");
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?{query}&current=temperature_2m,weather_code,relative_humidity_2m,wind_speed_10m,wind_direction_10m,is_day"
    );
    let data = request(&format!("{url}&hourly=temperature_2m,weather_code&daily=temperature_2m_min,temperature_2m_max,weather_code&forecast_days=5&timezone=auto"))
        .or_else(|| request(&url))?;
    let temp = data["current"]["temperature_2m"].as_f64()?;
    let sky = condition(data["current"]["weather_code"].as_u64()? as u8);
    let mut outlook = Outlook::read(&data);
    if let Some(air) = request(&format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?{query}&current=us_aqi,pm2_5"
    )) {
        outlook.aqi = air_quality(&air);
    }
    Some((format!("{city}   {temp:.0} °C   {sky}"), outlook))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_invalid_city_coordinates_and_duplicates() {
        let data = serde_json::json!({"results": [
            {"name":"成都", "latitude": 91, "longitude":110},
            {"name":"成都", "admin1":"四川省", "country":"中国", "latitude":30.57, "longitude":104.06},
            {"name":"北京", "admin1":"北京", "country":"中国", "latitude":39.9, "longitude":116.4}
        ]});
        let list = cities(&data);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].region, "四川省 · 中国");
        assert_eq!(list[1].region, "中国");
    }

    #[test]
    fn preset_and_condition_match_station() {
        assert_eq!(preset_coordinates("厦门市"), Some([24.4798, 118.0819]));
        assert_eq!(preset_coordinates("新加坡"), Some([1.3521, 103.8198]));
        assert_eq!(preset_coordinates(""), None);
        assert_eq!(condition(3), "阴");
        assert_eq!(condition(95), "雷阵雨");
    }

    #[test]
    fn current_weather_handles_missing_and_real_measurements() {
        let data = serde_json::json!({"current": {
            "relative_humidity_2m":78.2,"wind_speed_10m":9.1, "wind_direction_10m":135,
            "is_day":0, "us_aqi":42.0
        }});
        let out = Outlook::read(&data);
        assert_eq!(out.wind, "东南风 2级");
        assert_eq!(out.humidity, "78%");
        assert!(out.night);
        assert_eq!(air_quality(&data), "优 42");
        assert!(air_quality(&Value::Null).is_empty());
        assert_eq!(Outlook::read(&Value::Null), Outlook::default());
    }
}
