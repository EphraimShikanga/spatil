use super::*;

#[test]
fn summary_reports_percentiles() {
    let mut s = Series::default();
    for v in 1..=100 {
        s.push(v as f32);
    }
    let r = s.summary();
    assert_eq!(r["n"], 100);
    assert_eq!(r["p50"], 51.0);
    assert_eq!(r["p95"], 95.0);
    assert_eq!(r["max"], 100.0);
    assert_eq!(r["avg"], 50.5);
}

#[test]
fn empty_series_is_null() {
    assert!(Series::default().summary().is_null());
}

#[test]
fn series_keeps_only_the_window() {
    let mut s = Series::default();
    for v in 0..(WINDOW + 10) {
        s.push(v as f32);
    }
    assert_eq!(s.0.len(), WINDOW);
    assert_eq!(s.0.front().copied(), Some(10.0));
}

#[test]
fn late_intervals_count_missed_refreshes() {
    let mut stats = FrameStats::new(false);
    stats.set_refresh_hz(60);
    stats.record_interval(16.7);
    stats.record_interval(33.3);
    stats.record_interval(50.0);
    assert_eq!(stats.late, 2);
    assert_eq!(stats.missed_refreshes, 3);
}

#[test]
fn no_refresh_rate_means_no_late_counting() {
    let mut stats = FrameStats::new(false);
    stats.record_interval(100.0);
    assert_eq!(stats.late, 0);
    assert_eq!(stats.interval.0.len(), 1);
}

#[test]
fn reset_clears_samples_but_keeps_refresh_rate() {
    let mut stats = FrameStats::new(false);
    let mut commits = CommitStats::default();
    stats.set_refresh_hz(144);
    commits.record_shm_upload(Duration::from_millis(2), 64, true);
    commits.record_dmabuf_commit();
    stats.reset();
    commits.reset();
    let r = stats.report("drm", true, &commits);
    assert_eq!(r["shm_commits"], 0);
    assert_eq!(r["dmabuf_commits"], 0);
    assert!(r["shm_upload_ms"].is_null());
    assert_eq!(r["refresh_hz"], 144);
}
