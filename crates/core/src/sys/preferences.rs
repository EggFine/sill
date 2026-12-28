//! Per-user preferences for which Windows owns the storage format.

use anyhow::{Result, ensure};
use windows::Win32::UI::WindowsAndMessaging::{
    ANIMATIONINFO, SPI_GETANIMATION, SPI_GETMOUSE, SPI_SETANIMATION, SPI_SETMOUSE, SPIF_SENDCHANGE,
    SPIF_UPDATEINIFILE, SystemParametersInfoW,
};

fn mouse() -> Result<[i32; 3]> {
    let mut values = [0i32; 3];
    // SAFETY: SPI_GETMOUSE fills precisely three integers, owned for this call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETMOUSE,
            0,
            Some(values.as_mut_ptr().cast()),
            Default::default(),
        )?;
    }
    Ok(values)
}

pub fn acceleration() -> Result<u32> {
    Ok(mouse()?[2].try_into()?)
}

pub fn set_acceleration(value: u32) -> Result<()> {
    ensure!(value <= 2, "unsupported mouse acceleration");
    // Keep both thresholds, even if the user changed them since the backup.
    let mut values = mouse()?;
    values[2] = value as i32;
    // SAFETY: SPI_SETMOUSE reads the same three-integer buffer as SPI_GETMOUSE.
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            Some(values.as_mut_ptr().cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )?;
    }
    Ok(())
}

pub fn animation() -> Result<u32> {
    let mut info = ANIMATIONINFO {
        cbSize: size_of::<ANIMATIONINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the initialized size and the writable object describe ANIMATIONINFO.
    unsafe {
        SystemParametersInfoW(
            SPI_GETANIMATION,
            info.cbSize,
            Some((&raw mut info).cast()),
            Default::default(),
        )?;
    }
    Ok(info.iMinAnimate.try_into()?)
}

pub fn set_animation(value: u32) -> Result<()> {
    ensure!(value <= 1, "unsupported window animation");
    let mut info = ANIMATIONINFO {
        cbSize: size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: value as i32,
    };
    // SAFETY: SPI_SETANIMATION takes this structure and its size for this call.
    unsafe {
        SystemParametersInfoW(
            SPI_SETANIMATION,
            info.cbSize,
            Some((&raw mut info).cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )?;
    }
    Ok(())
}
