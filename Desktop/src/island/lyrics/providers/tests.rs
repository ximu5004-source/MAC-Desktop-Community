use super::super::{Sources, online};
use super::*;

fn song(source: &str, name: &str, artist: &str) -> Song {
    Song {
        source: source.into(),
        name: name.into(),
        artist: artist.into(),
        playing: true,
    }
}

#[test]
fn online_preferences_and_player_identity_gate_lookups() {
    let qq = song("QQMusic.exe", "A", "B");
    assert_eq!(player(&qq.source), Some(Player::Qq));
    assert_eq!(
        player("Netease.CloudMusic_123!CloudMusic"),
        Some(Player::NetEase)
    );
    let offline = Sources {
        player: false,
        lrclib: false,
    };
    assert!(online(&qq, 120000, offline, || true).is_none());
    let both = Sources {
        player: true,
        lrclib: true,
    };
    assert!(online(&qq, 120000, both, || false).is_none());
    for t in [
        song("browser.exe", "A", "B"),
        song("QQMusic", "", "B"),
        song("cloudmusic.exe", "A", " "),
    ] {
        assert!(online(&t, 0, both, || true).is_none());
    }
    let old: crate::layout::Layout = serde_json::from_value(json!({"online_lyrics":true})).unwrap();
    assert!(old.online_lyrics && !old.player_lyrics);
}

#[test]
fn prefers_matching_version_artist_list_and_nearest_duration() {
    let track = song("QQMusic.exe", "Song", "B / A");
    let catalog = json!({"code":0,"subcode":0,"data":{"song":{"list":[
        {"songid":5,"songname":"Song","singer":[{"name":"A"},{"name":"B"}],"interval":180}
    ]}}});
    assert_eq!(Player::Qq.song_id(&catalog, &track, 180000), Some(5));
    assert!(
        Player::Qq
            .song_id(&json!({"code":0,"req":{"code":2001}}), &track, 180000)
            .is_none()
    );
    let result = json!({"code":0,"req":{"code":0,"data":{"body":{"song":{"list":[
        {"id":1,"name":"Song","title":"Song (Live)","singer":[{"name":"B"},{"name":"A"}],"interval":180},
        {"id":2,"title":"Song","singer":[{"name":"B"}],"interval":180},
        {"id":3,"title":"song","singer":[{"name":"A"},{"name":"B"}],"interval":178},
        {"id":4,"title":"Song","singer":[{"name":"A"},{"name":"B"}],"interval":180}
    ]}}}}});
    assert_eq!(Player::Qq.song_id(&result, &track, 180100), Some(4));
    assert_eq!(Player::Qq.song_id(&result, &track, 188000), None);
    let live = song("QQMusic.exe", "Song（Live）", "A、B");
    assert_eq!(Player::Qq.song_id(&result, &live, 180000), Some(1));
    let cloud = json!({"code":200, "result":{"songs":[
        {"id":9,"name":"Song","artists":[{"name":"A"},{"name":"B"}],"duration":180050}
    ]}});
    assert_eq!(Player::NetEase.song_id(&cloud, &track, 180000), Some(9));
    assert_eq!(Player::NetEase.song_id(&cloud, &live, 0), None);
}

#[test]
fn accepts_plain_timed_lyrics_only_for_the_requested_song() {
    let lrc = "[00:00.20]one\n[00:09]two";
    let mut qq = json!({"code":0,"req":{"code":0,"data":{
        "songID":45,"crypt":0,"qrc":0,"lyric":STANDARD.encode(lrc)
    }}});
    let cloud = json!({"code":200,"lrc":{"lyric":lrc}});
    let lines = Player::Qq.timed(&qq, 45).unwrap();
    assert_eq!(lines, [(200, "one".into()), (9000, "two".into())]);
    assert_eq!(Player::NetEase.timed(&cloud, 45), Some(lines));
    assert!(Player::Qq.timed(&qq, 46).is_none());
    qq["req"]["data"]["crypt"] = json!(1);
    assert!(Player::Qq.timed(&qq, 45).is_none());
    qq["req"]["data"]["crypt"] = json!(0);
    qq["req"]["data"]["lyric"] = json!("%%%");
    assert!(Player::Qq.timed(&qq, 45).is_none());
    for response in [
        json!({"code":200,"lrc":{"lyric":"[00:00]"}}),
        json!({"code":200,"nolyric":true,"lrc":{"lyric":lrc}}),
        json!({"code":403,"lrc":{"lyric":lrc}}),
        json!({"code":200,"lrc":{"lyric":"untimed"}}),
    ] {
        assert!(Player::NetEase.timed(&response, 45).is_none());
    }
}

fn check_service(track: Song, duration: i64) {
    if std::env::var_os("MAC_DESKTOP_TEST_LYRICS").is_none() {
        return;
    }
    let sources = Sources {
        player: true,
        lrclib: false,
    };
    let lines = online(&track, duration, sources, || true).expect("player service timed lyrics");
    assert!(lines.len() > 10 && lines.windows(2).all(|w| w[0].0 < w[1].0));
    println!("{} timed entries from {}", lines.len(), track.source);
}

#[test]
#[ignore = "requires QQ Music connectivity"]
fn live_qq_music() {
    check_service(song("QQMusic.exe", "晴天", "周杰伦"), 269000);
}

#[test]
#[ignore = "requires NetEase Cloud Music connectivity"]
fn live_netease() {
    check_service(song("cloudmusic.exe", "夜空中最亮的星", "逃跑计划"), 252235);
}

#[test]
#[ignore = "requires a local Windows music session"]
fn player_session_identity() {
    if std::env::var_os("MAC_DESKTOP_TEST_SESSION").is_none() {
        return;
    }
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .unwrap()
        .join()
        .unwrap();
    let sessions = manager.GetSessions().unwrap();
    let mut supported = 0;
    for i in 0..sessions.Size().unwrap() {
        let session = sessions.GetAt(i).unwrap();
        let source = session.SourceAppUserModelId().unwrap().to_string_lossy();
        if let Some(provider) = player(&source) {
            let metadata = session
                .TryGetMediaPropertiesAsync()
                .unwrap()
                .join()
                .unwrap();
            let playing = session.GetPlaybackInfo().unwrap().PlaybackStatus().unwrap() ==
                windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
            let timeline = session.GetTimelineProperties().ok();
            let flags = timeline.as_ref().map(|v| {
                (
                    v.EndTime().is_ok_and(|t| t.Duration > 0),
                    v.MaxSeekTime().is_ok_and(|t| t.Duration > 0),
                    v.Position().is_ok_and(|t| t.Duration > 0),
                    v.LastUpdatedTime()
                        .is_ok_and(|t| t.UniversalTime > 116444736000000000),
                )
            });
            let tagged =
                !metadata.Title().unwrap().is_empty() && !metadata.Artist().unwrap().is_empty();
            println!(
                "{provider:?} metadata={tagged} playing={playing} (duration, seek, position, timestamp)={flags:?}"
            );
            supported += 1;
        }
    }
    println!(
        "Recognized {supported} music sessions out of {}",
        sessions.Size().unwrap()
    );
}
