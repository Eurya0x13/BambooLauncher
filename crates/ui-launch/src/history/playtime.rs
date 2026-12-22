//! Monotonic durations, persisted independently of deletable diagnostic records.
use super::*;
use std::time::Instant;

const FILE: &str = "playtime.json";

#[derive(Default, Serialize, Deserialize)]
pub struct Stats {
    launches: u64,
    total_ms: u64,
    pub last_start: i64,
    last_session: Option<Uuid>,
    last_ms: u64,
}

#[derive(Default)]
pub struct Clock {
    start: std::sync::OnceLock<(Instant, i64)>,
    stop: std::sync::OnceLock<Instant>,
}

impl Clock {
    pub fn started(&self) {
        self.start
            .get_or_init(|| (Instant::now(), Utc::now().timestamp_millis()));
    }

    pub fn stopped(&self) {
        self.stop.get_or_init(Instant::now);
    }

    pub fn save(&self, instance: &Path, id: Uuid) -> anyhow::Result<()> {
        let Some(&(start, stamp)) = self.start.get() else {
            return Ok(());
        };

        let elapsed = self
            .stop
            .get()
            .copied()
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(start);
        let _lock = store::lock(&instance.join("playtime.lock"))?;
        let mut stats = Stats::read(instance)?;

        if stats.last_session != Some(id) {
            if stamp < stats.last_start {
                return Ok(());
            }

            stats.last_start = stamp;
            stats.last_session = Some(id);
            stats.last_ms = 0;
            stats.launches = stats.launches.saturating_add(1);
        }

        let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        stats.total_ms = stats
            .total_ms
            .saturating_add(ms.saturating_sub(stats.last_ms));
        stats.last_ms = stats.last_ms.max(ms);

        store::write(&instance.join(FILE), &stats)
    }
}

impl Stats {
    pub fn read(instance: &Path) -> anyhow::Result<Self> {
        match File::open(instance.join(FILE)) {
            Ok(f) => Ok(serde_json::from_reader(io::BufReader::new(f))?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn summary(&self) -> Option<(String, String)> {
        if self.launches == 0 {
            return None;
        }

        let last = chrono::DateTime::from_timestamp_millis(self.last_start)?
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let sec = self.total_ms / 1000;
        let duration = format!("{}:{:02}:{:02}", sec / 3600, (sec / 60) % 60, sec % 60);

        Some((last, duration))
    }

    pub fn display(&self, cx: &App) -> Option<Div> {
        let (last, duration) = self.summary()?;

        Some(
            row().flex_wrap().gap(SPACE_S4).children(
                [
                    tr_format!("启动 {} 次", self.launches),
                    tr_format!("累计游玩 {}", duration),
                    tr_format!("最近游玩 {}", last),
                ]
                .into_iter()
                .map(|text| TEXT_CAPTION.apply(muted(text, cx))),
            ),
        )
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/playtime.rs"]
mod tests;
