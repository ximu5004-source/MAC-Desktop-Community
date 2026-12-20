use super::{Song, parse};
use crate::widget_data::{LyricService, percent_encode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Player {
    Qq,
    NetEase,
}

pub(super) fn player(id: &str) -> Option<Player> {
    let id = id.to_ascii_lowercase();
    if id.contains("qqmusic") || id.contains("qq音乐") {
        Some(Player::Qq)
    } else if ["cloudmusic", "neteasemusic", "网易云音乐"]
        .iter()
        .any(|name| id.contains(name))
    {
        Some(Player::NetEase)
    } else {
        None
    }
}

fn qq_request(module: &str, method: &str, param: Value) -> String {
    let req = json!({"req": {"module":module, "method":method, "param":param}});
    format!(
        "/cgi-bin/musicu.fcg?data={}",
        percent_encode(&req.to_string())
    )
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('（', "(")
        .replace('）', ")")
        .replace(" (", "(")
}

fn artists(s: &str) -> Vec<String> {
    let mut names = s
        .split(['/', '、', ',', '，', ';', '；', '&', '＆'])
        .map(normalized)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    names
}

pub(super) fn same_artists(a: &str, b: &str) -> bool {
    let a = artists(a);
    !a.is_empty() && a == artists(b)
}

impl Player {
    fn service(self) -> LyricService {
        match self {
            Self::Qq => LyricService::Qq,
            Self::NetEase => LyricService::NetEase,
        }
    }

    fn search(self, track: &Song) -> String {
        let query = format!("{} {}", track.name.trim(), track.artist.trim());
        match self {
            Self::NetEase => format!(
                "/api/search/get/web?s={}&type=1&offset=0&limit=8",
                percent_encode(&query)
            ),
            Self::Qq => qq_request(
                "music.search.SearchCgiService",
                "DoSearchForQQMusicDesktop",
                json!({"query":query, "num_per_page":8, "page_num":1, "search_type":0}),
            ),
        }
    }

    fn song_id(self, data: &Value, track: &Song, duration: i64) -> Option<u64> {
        let (list, title, credits, id_key) = match self {
            Self::NetEase if data["code"] == 200 => {
                (&data["result"]["songs"], "name", "artists", "id")
            }
            Self::Qq
                if data["code"] == 0
                    && data["subcode"] == 0
                    && data["data"]["song"]["list"].is_array() =>
            {
                (
                    &data["data"]["song"]["list"],
                    "songname",
                    "singer",
                    "songid",
                )
            }
            Self::Qq if data["code"] == 0 && data["req"]["code"] == 0 => (
                &data["req"]["data"]["body"]["song"]["list"],
                "title",
                "singer",
                "id",
            ),
            _ => return None,
        };
        let wanted = normalized(&track.name);
        list.as_array()?
            .iter()
            .take(8)
            .filter_map(|song| {
                // QQ's title includes version labels such as (Live), while name can omit them.
                if normalized(song[title].as_str()?) != wanted {
                    return None;
                }
                let names = song[credits]
                    .as_array()?
                    .iter()
                    .map(|v| v["name"].as_str())
                    .collect::<Option<Vec<_>>>()?
                    .join("/");
                if !same_artists(&names, &track.artist) {
                    return None;
                }
                let delta = if duration > 0 {
                    let ms = match self {
                        Self::Qq => song["interval"].as_i64()?.checked_mul(1000)?,
                        Self::NetEase => song["duration"].as_i64()?,
                    };
                    ms.abs_diff(duration)
                } else {
                    0
                };
                let id = song[id_key].as_u64()?;
                (id > 0 && delta <= 3000).then_some((delta, id))
            })
            .min_by_key(|(delta, _)| *delta)
            .map(|(_, id)| id)
    }

    fn lyric_path(self, id: u64) -> String {
        match self {
            Self::NetEase => format!("/api/song/lyric?id={id}&lv=1&kv=1&tv=-1"),
            Self::Qq => qq_request(
                "music.musichallSong.PlayLyricInfo",
                "GetPlayLyricInfo",
                json!({"songID":id, "qrc":0, "trans":0, "roma":0, "crypt":0, "ct":19, "cv":0}),
            ),
        }
    }

    fn timed(self, response: &Value, id: u64) -> Option<Vec<(i64, String)>> {
        let lines = match self {
            Self::NetEase if response["code"] == 200 => {
                if response["nolyric"] == true || response["uncollected"] == true {
                    return None;
                }
                parse(response["lrc"]["lyric"].as_str()?)
            }
            Self::Qq if response["code"] == 0 && response["req"]["code"] == 0 => {
                let data = &response["req"]["data"];
                if data["songID"].as_u64()? != id || data["crypt"] != 0 || data["qrc"] != 0 {
                    return None;
                }
                let bytes = STANDARD.decode(data["lyric"].as_str()?.trim()).ok()?;
                parse(std::str::from_utf8(&bytes).ok()?)
            }
            _ => return None,
        };
        lines
            .iter()
            .any(|(_, line)| !line.is_empty())
            .then_some(lines)
    }

    pub(super) fn lookup(
        self,
        track: &Song,
        duration: i64,
        current: impl Fn() -> bool,
    ) -> Option<Vec<(i64, String)>> {
        let mut id = None;
        if self == Self::Qq {
            let query = percent_encode(&format!("{} {}", track.name.trim(), track.artist.trim()));
            let path = format!(
                "/soso/fcgi-bin/client_search_cp?w={query}&format=json&p=1&n=8&inCharset=utf-8&outCharset=utf-8"
            );
            if let Some(results) = LyricService::QqSearch.get(&path) {
                id = self.song_id(&results, track, duration);
            }
        }
        let id = id.or_else(|| {
            if !current() {
                return None;
            }
            let results = self.service().get(&self.search(track))?;
            self.song_id(&results, track, duration)
        })?;
        if !current() {
            return None;
        }
        let response = self.service().get(&self.lyric_path(id))?;
        self.timed(&response, id)
    }
}

#[cfg(test)]
mod tests;
