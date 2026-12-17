//! Sole scanner-side owner of UART commands and retuning deadlines.
use airhound::ble_health::Retune;
use airhound::ble_plan::{Decoder, Plan};
use bt_hci::cmd::le::LeSetScanEnable;

use embassy_futures::select::{select, Either};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use esp_hal::uart::UartRx;

pub(super) fn select_channel(mode: u32) -> u32 {
    assert!(mode <= 3);
    // SAFETY: original ESP32 libbtdm_app (esp-wifi-sys-esp32 0.1.0),
    // scan_mode_config_t in/out, 0..=3 only after HCI init with scanning off.
    // https://github.com/espressif/esp-idf/issues/4705#issuecomment-705937243
    unsafe extern "C" {
        fn scan_channel_setting(mode: u32) -> u32;
    }
    unsafe { scan_channel_setting(mode) }
}

pub async fn run<E, F: core::future::Future<Output = Result<(), trouble_host::BleHostError<E>>>>(
    mut rx: UartRx<'static, esp_hal::Async>,
    mut command: impl FnMut(LeSetScanEnable) -> F,
) -> (
    Retune,
    Option<core::num::NonZeroU8>,
    Option<airhound::ble_health::Attempt>,
) {
    let mut ordinal = 0u32;
    let mut decoder = Decoder::default();
    let mut announce = Instant::now();
    let mut rotate = Instant::MAX;
    let mut plan =
        airhound::ble_scan_control::CONFIGURED_SCAN_CHANNEL.map_or(Plan::Automatic, Plan::Fixed);
    let mut index = 0;
    loop {
        let now = Instant::now();
        if now >= announce {
            log::info!("AirHound BLE control v1");
            announce = now + Duration::from_secs(3);
        }
        let old = plan.channel(index);
        let ack = if now >= rotate {
            if let Plan::Rotating { len, .. } = plan {
                index = (index + 1) % len;
            }
            None
        } else {
            let mut bytes = [0; 32];
            match select(Timer::at(announce.min(rotate)), rx.read_async(&mut bytes)).await {
                Either::First(_) => continue,
                Either::Second(Err(_)) => {
                    decoder.discard_line();
                    embassy_futures::yield_now().await;
                    continue;
                }
                Either::Second(Ok(n)) => {
                    embassy_futures::yield_now().await;
                    let mut request = None;
                    for &b in &bytes[..n] {
                        if let Some(parsed) = decoder.push(b) {
                            request = Some(parsed);
                        }
                    }
                    let Some((next, id)) = request else { continue };
                    let Ok(slot) = crate::psram_output::pool().reserve_ble_ack() else {
                        continue;
                    };
                    plan = next;
                    index = 0;
                    Some((id, slot))
                }
            }
        };
        let next = plan.channel(index);
        if old != next {
            ordinal = ordinal.saturating_add(1);
            let attempt = core::num::NonZeroU32::new(ordinal).map(|n| (n, old, next));
            // Keep one deadline across both commands. Only a returned HCI
            // error carries a controller status. Never retry after timeout.
            let timeout = core::cell::Cell::new(Retune::DisableTimeout);
            match with_timeout(
                Duration::from_secs(5),
                airhound::ble_scan_control::retune(
                    next,
                    &super::SCAN_SETTING,
                    &timeout,
                    select_channel,
                    &mut command,
                ),
            )
            .await
            {
                Ok(Ok(())) => {}
                Err(_) => return (timeout.get(), None, attempt),
                Ok(Err((stage, error))) => {
                    let status = match error {
                        Some(trouble_host::BleHostError::BleHost(trouble_host::Error::Hci(
                            err,
                        ))) => core::num::NonZeroU8::new(err.to_status().into_inner()),
                        _ => None,
                    };
                    return (stage, status, attempt);
                }
            }
        }
        rotate = match plan {
            Plan::Rotating { dwell_ms, .. } => {
                Instant::now() + Duration::from_millis(dwell_ms.into())
            }
            _ => Instant::MAX,
        };
        if let Some((id, slot)) = ack {
            if slot
                .commit_ble_ack(plan, id, Instant::now().as_micros())
                .is_err()
            {
                return (Retune::AckClosed, None, None);
            }
        }
    }
}
