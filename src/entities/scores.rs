#[derive(sqlx::FromRow)]
pub struct MinimalScore {
    #[sqlx(rename = "id")]
    pub score_id: i64,
    #[sqlx(rename = "userid")]
    pub user_id: i64,
    #[sqlx(rename = "play_mode")]
    pub mode: i8,
    pub score: i64,
    #[sqlx(rename = "pp")]
    pub performance: f32,
    pub time: i32,

    pub beatmap_md5: String,
}

#[derive(sqlx::FromRow)]
pub struct LastUserScore {
    #[sqlx(rename = "id")]
    pub score_id: i64,
    #[sqlx(rename = "userid")]
    pub user_id: i64,
    #[sqlx(rename = "play_mode")]
    pub mode: i8,
    pub mods: i32,
    pub score: i64,
    #[sqlx(rename = "pp")]
    pub performance: f32,
    pub max_combo: i32,
    pub accuracy: f32,
    pub time: i32,
    #[sqlx(rename = "completed")]
    pub status: i8,
    #[sqlx(rename = "300_count")]
    pub count_300: i16,
    #[sqlx(rename = "100_count")]
    pub count_100: i16,
    #[sqlx(rename = "50_count")]
    pub count_50: i16,
    #[sqlx(rename = "misses_count")]
    pub miss_count: i16,

    pub beatmap_id: i32,
    #[sqlx(rename = "beatmapset_id")]
    pub beatmap_set_id: i32,
    pub beatmap_md5: String,
    pub song_name: String,
    pub beatmap_max_combo: i32,
}
