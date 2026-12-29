use glass_ui::Meter;

const GB: u64 = 1 << 30;

pub fn display(memory: Option<(u64, u64)>) -> Meter {
    let mut meter = Meter::new("Memory", '\u{EEA0}');
    let Some((total, available)) = memory else {
        return meter;
    };
    if total == 0 || available > total {
        return meter;
    }

    let used = total - available;
    meter.fraction = Some(used as f64 / total as f64);
    meter.summary = format!("{:.1} GB", used as f64 / GB as f64);
    let total_gb = (total as f64 / GB as f64 * 10.).round() / 10.;
    meter.detail = format!("{} of {total_gb} GB", meter.summary);
    meter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_compact_and_expanded_labels() {
        let reading = display(Some((32 * GB, 19 * GB + GB / 2)));
        assert_eq!(reading.percent(), "39%");
        assert_eq!(reading.summary, "12.5 GB");
        assert_eq!(reading.detail, "12.5 GB of 32 GB");
        assert_eq!(
            display(Some((31 * GB + GB / 2, GB))).detail,
            "30.5 GB of 31.5 GB"
        );
    }

    #[test]
    fn invalid_samples_never_become_zero_usage() {
        for missing in [None, Some((0, 0)), Some((GB, GB + 1))] {
            let reading = display(missing);
            assert_eq!(reading.fraction, None);
            assert_eq!(reading.detail, "Unavailable");
        }
        assert_eq!(display(Some((GB, GB))).percent(), "0%");
        assert_eq!(display(Some((GB, 0))).percent(), "100%");
    }
}
