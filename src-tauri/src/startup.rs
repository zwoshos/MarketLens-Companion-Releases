#[cfg(target_os = "windows")]
pub async fn sync(requested: Option<bool>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || sync_windows(requested))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn sync_windows(requested: Option<bool>) -> windows::core::Result<bool> {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    use windows_sys::Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    };

    let mut length = 0;
    // An unpackaged development run has no package startup task.
    match unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) } {
        APPMODEL_ERROR_NO_PACKAGE => return Ok(false),
        ERROR_INSUFFICIENT_BUFFER => {}
        error => {
            return Err(windows::core::Error::from_hresult(
                windows::core::HRESULT::from_win32(error),
            ));
        }
    }

    // This worker owns the WinRT initialization and keeps waits off the UI thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let result = sync_task(requested);
    unsafe { RoUninitialize() };
    result
}

#[cfg(target_os = "windows")]
fn sync_task(requested: Option<bool>) -> windows::core::Result<bool> {
    use windows::{
        core::HSTRING,
        ApplicationModel::{StartupTask, StartupTaskState},
    };

    let task = StartupTask::GetAsync(&HSTRING::from("MarketLensCompanionStartup"))?.get()?;
    let state = match (requested, task.State()?) {
        (Some(true), StartupTaskState::Disabled) => task.RequestEnableAsync()?.get()?,
        (Some(false), StartupTaskState::Enabled) => {
            task.Disable()?;
            task.State()?
        }
        (_, state) => state,
    };
    Ok(matches!(
        state,
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
    ))
}

#[cfg(not(target_os = "windows"))]
pub async fn sync(_requested: Option<bool>) -> Result<bool, String> {
    Ok(false)
}
