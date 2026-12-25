use crate::adapters::performance_service::{PerformanceRequest, PerformanceResult, calculate_pp};
use crate::common::error::ServiceResult;
use crate::common::website;
use crate::models::performance::PerformanceRequestArgs;
use bancho_protocol::structures::{Mode, Mods};

const DEFAULT_ACCURACIES: [f32; 5] = [100.0, 99.0, 98.0, 95.0, 90.0];

pub async fn fetch_pp_message(args: PerformanceRequestArgs) -> ServiceResult<String> {
    let requests: Vec<_> = accuracies(&args)
        .into_iter()
        .map(|accuracy| PerformanceRequest {
            beatmap_id: args.beatmap_id,
            beatmap_md5: args.beatmap_md5.clone(),
            mode: args.mode,
            mods: args.mods,
            max_combo: args.max_combo.unwrap_or(args.beatmap_max_combo),
            accuracy,
            miss_count: args.miss_count,
        })
        .collect();
    let results = calculate_pp(&requests).await?;
    let beatmap_link = website::get_beatmap_link(args.beatmap_id);
    Ok(pp_message(&args, &beatmap_link, &results))
}

fn accuracies(args: &PerformanceRequestArgs) -> Vec<f32> {
    match args.accuracy {
        Some(accuracy) => vec![accuracy],
        // A play with misses can't have 100%
        None if args.miss_count > 0 => DEFAULT_ACCURACIES[1..].to_vec(),
        None => DEFAULT_ACCURACIES.to_vec(),
    }
}

fn pp_message(
    args: &PerformanceRequestArgs,
    beatmap_link: &str,
    results: &[PerformanceResult],
) -> String {
    let Some(first) = results.first() else {
        return "Failed calculating performance: empty response".to_owned();
    };

    let song_name = &args.beatmap_song_name;
    let mods = Mods::from_bits_truncate(args.mods);
    let mut details = vec![
        format!("[{beatmap_link} {song_name}] {mods}")
            .trim_end()
            .to_owned(),
        format!("{:.2}★", first.stars),
    ];
    // The other modes' results have no AR and OD
    if args.mode == Mode::Standard as i32 {
        details.push(format!("AR{:.2} OD{:.2}", first.ar, first.od));
    }
    if let Some(max_combo) = args.max_combo {
        details.push(format!("{max_combo}x"));
    }
    match args.miss_count {
        0 => {}
        1 => details.push("1 miss".to_owned()),
        count => details.push(format!("{count} misses")),
    }

    let pp: Vec<_> = results
        .iter()
        .map(|result| format!("{}%: {:.2}pp", result.accuracy, result.pp))
        .collect();
    format!("{}\n✦ {}", details.join(" | "), pp.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(mode: i32, miss_count: i32) -> PerformanceRequestArgs {
        PerformanceRequestArgs {
            beatmap_id: 75,
            beatmap_md5: String::new(),
            beatmap_song_name: "Artist - Song [Normal]".to_owned(),
            beatmap_max_combo: 314,
            mode,
            mods: 0,
            accuracy: None,
            max_combo: None,
            miss_count,
        }
    }

    fn result(accuracy: f32, pp: f32) -> PerformanceResult {
        PerformanceResult {
            max_combo: 314,
            stars: 2.4,
            pp,
            ar: 6.0,
            od: 5.5,
            score_combo: 314,
            accuracy,
        }
    }

    #[test]
    fn lists_accuracies_unless_the_player_names_one() {
        assert_eq!(accuracies(&args(0, 0)), [100.0, 99.0, 98.0, 95.0, 90.0]);
        assert_eq!(accuracies(&args(0, 3)), [99.0, 98.0, 95.0, 90.0]);
        let named = PerformanceRequestArgs {
            accuracy: Some(96.5),
            ..args(0, 3)
        };
        assert_eq!(accuracies(&named), [96.5]);
    }

    #[test]
    fn shows_the_play_and_its_pp() {
        let hidden = PerformanceRequestArgs {
            mods: Mods::Hidden.bits(),
            max_combo: Some(200),
            ..args(0, 2)
        };
        assert_eq!(
            pp_message(
                &hidden,
                "https://x/b/75",
                &[result(99.0, 28.171), result(96.5, 20.0)]
            ),
            "[https://x/b/75 Artist - Song [Normal]] +HD | 2.40★ | AR6.00 OD5.50 | 200x | 2 misses\n✦ 99%: 28.17pp | 96.5%: 20.00pp",
        );
        assert_eq!(
            pp_message(&args(1, 0), "https://x/b/75", &[result(100.0, 30.0)]),
            "[https://x/b/75 Artist - Song [Normal]] | 2.40★\n✦ 100%: 30.00pp",
        );
    }
}
