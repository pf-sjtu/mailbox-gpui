use super::*;

pub(crate) fn current_epoch_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub(crate) fn save_stamped_to_paths(config: &AppConfig, paths: &AppPaths) -> AppResult<()> {
    paths.ensure_config_dir()?;
    let text = serde_json::to_vec_pretty(config).map_err(|error| AppError::Internal {
        code: "SETTINGS_JSON_ENCODE_FAILED".to_owned(),
        message: error.to_string(),
        retryable: false,
    })?;
    let settings_file = paths.settings_file();
    let temp_file = paths
        .config_dir()
        .join(format!(".{SETTINGS_FILE}.{}.tmp", uuid::Uuid::new_v4()));
    let write_result = (|| -> AppResult<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_file)
            .map_err(|error| config_io_error(&error))?;
        file.write_all(&text)
            .map_err(|error| config_io_error(&error))?;
        file.sync_all().map_err(|error| config_io_error(&error))?;
        drop(file);
        // `rename` maps to a replace operation on supported Windows filesystems. It never
        // deletes the destination first, so a failure leaves the prior configuration intact.
        fs::rename(&temp_file, &settings_file).map_err(|error| config_io_error(&error))
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_file);
    }
    write_result
}

pub(crate) fn config_io_error(error: &std::io::Error) -> AppError {
    AppError::Storage {
        code: "CONFIG_IO_ERROR".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}
