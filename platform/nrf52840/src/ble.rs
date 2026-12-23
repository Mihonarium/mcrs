//! Single-link Nordic UART peripheral. One MeshCore frame per write/notification.
use core::cell::{Cell, RefCell};
use embassy_nrf::usb::vbus_detect::{SoftwareVbusDetect, VbusDetect};
use embassy_time::{Instant, Timer};
use heapless::Vec;
use mcrs_repeater::{
    app::AppContext,
    platform::{Platform, Storage},
};
use nrf_softdevice::{
    Softdevice,
    ble::{
        Connection, SecurityMode, gatt_server, peripheral,
        security::{IoCapabilities, SecurityHandler},
    },
    raw,
};

#[nrf_softdevice::gatt_service(uuid = "6e400001-b5a3-f393-e0a9-e50e24dcca9e")]
pub struct Uart {
    #[characteristic(
        uuid = "6e400002-b5a3-f393-e0a9-e50e24dcca9e",
        write,
        write_without_response,
        security = "mitm"
    )]
    pub rx: Vec<u8, 244>,
    #[characteristic(
        uuid = "6e400003-b5a3-f393-e0a9-e50e24dcca9e",
        notify,
        security = "mitm"
    )]
    pub tx: Vec<u8, 244>,
}
#[nrf_softdevice::gatt_server]
pub struct Server {
    pub uart: Uart,
}

use nrf_softdevice::ble::{EncryptionInfo, IdentityKey, MasterId};
// Keep a single bonded phone. A second successful pairing replaces it.
static BOND: critical_section::Mutex<Cell<Option<(MasterId, EncryptionInfo)>>> =
    critical_section::Mutex::new(Cell::new(None));
#[cfg(feature = "ble-store")]
#[path = "phone_flash.rs"]
pub mod flash;
struct Pair;
impl SecurityHandler for Pair {
    fn can_bond(&self, _: &Connection) -> bool {
        true
    }
    fn on_bonded(&self, _: &Connection, id: MasterId, key: EncryptionInfo, _: IdentityKey) {
        critical_section::with(|cs| BOND.borrow(cs).set(Some((id, key))));
    }
    fn get_key(&self, _: &Connection, id: MasterId) -> Option<EncryptionInfo> {
        critical_section::with(|cs| BOND.borrow(cs).get())
            .filter(|(saved, _)| *saved == id)
            .map(|(_, key)| key)
    }
    fn security_params(&self, _: &Connection) -> raw::ble_gap_sec_params_t {
        let mut p = nrf_softdevice::ble::default_security_params();
        p.set_mitm(1);
        p.set_bond(1);
        p.kdist_own.set_enc(1);
        p.kdist_peer.set_id(1);
        p.set_io_caps(self.io_capabilities().to_raw());
        p.min_key_size = 16;
        p
    }
    fn io_capabilities(&self) -> IoCapabilities {
        IoCapabilities::DisplayOnly
    }
    fn display_passkey(&self, _: &[u8; 6]) {} // provisioned out of band
}

const PIN: &[u8] = env!("MCRS_BLE_PIN", "Set a unique six digit BLE passkey").as_bytes();
const _: () = {
    assert!(PIN.len() == 6);
    let mut i = 0;
    while i < 6 {
        assert!(PIN[i].is_ascii_digit());
        i += 1
    }
};

pub fn enable() -> (&'static Softdevice, Server) {
    let sd = Softdevice::enable(&nrf_softdevice::Config {
        clock: Some(raw::nrf_clock_lf_cfg_t {
            source: raw::NRF_CLOCK_LF_SRC_XTAL as u8,
            accuracy: raw::NRF_CLOCK_LF_ACCURACY_50_PPM as u8,
            rc_ctiv: 0,
            rc_temp_ctiv: 0,
        }),
        conn_gap: Some(raw::ble_gap_conn_cfg_t {
            conn_count: 1,
            event_length: 6,
        }),
        conn_gatt: Some(raw::ble_gatt_conn_cfg_t { att_mtu: 247 }),
        conn_gatts: Some(raw::ble_gatts_conn_cfg_t {
            hvn_tx_queue_size: 6,
        }),
        common_vs_uuid: Some(raw::ble_common_cfg_vs_uuid_t { vs_uuid_count: 1 }),
        gatts_attr_tab_size: Some(raw::ble_gatts_cfg_attr_tab_size_t {
            attr_tab_size: 2048,
        }),
        gap_role_count: Some(raw::ble_gap_cfg_role_count_t {
            adv_set_count: 1,
            periph_role_count: 1,
            central_role_count: 0,
            central_sec_count: 0,
            _bitfield_1: raw::ble_gap_cfg_role_count_t::new_bitfield_1(0),
        }),
        ..Default::default()
    });
    assert!(set_passkey(PIN.try_into().unwrap()));
    let server = Server::new(sd).unwrap();
    (sd, server)
}
fn set_passkey(pin: &'static [u8; 6]) -> bool {
    let opt = raw::ble_opt_t {
        gap_opt: raw::ble_gap_opt_t {
            passkey: raw::ble_gap_opt_passkey_t {
                p_passkey: pin.as_ptr(),
            },
        },
    };
    // SAFETY: tag matches the union variant, PIN is six static ASCII digits.
    unsafe { raw::sd_ble_opt_set(raw::BLE_GAP_OPTS_BLE_GAP_OPT_PASSKEY, &opt) == 0 }
}
fn authenticated(c: &Connection) -> bool {
    matches!(
        c.security_mode(),
        SecurityMode::Mitm | SecurityMode::LescMitm
    )
}
/// Runs S140 and tells USB about its cable. S140 owns POWER and CLOCK, so the
/// USB driver can't watch them itself.
pub async fn drive(sd: &Softdevice, vbus: &SoftwareVbusDetect) {
    let watch = async {
        let mut ready = false;
        loop {
            let (mut power, mut clock) = (0, 0);
            // SAFETY: S140 is enabled and writes only to these two locals.
            let known = unsafe {
                raw::sd_power_usbregstatus_get(&mut power) == 0
                    && raw::sd_clock_hfclk_is_running(&mut clock) == 0
            };
            let cable = power & 1 != 0;
            if known && cable != vbus.is_usb_detected() {
                // USB needs the crystal. S140 otherwise runs it only for BLE.
                // SAFETY: S140 is enabled and neither call takes a pointer.
                unsafe {
                    if cable {
                        raw::sd_clock_hfclk_request()
                    } else {
                        raw::sd_clock_hfclk_release()
                    }
                };
                vbus.detected(cable);
                ready = false;
            } else if known && !ready && power & 2 != 0 && clock != 0 {
                vbus.ready();
                ready = true;
            }
            Timer::after_millis(100).await;
        }
    };
    embassy_futures::join::join(sd.run(), watch).await;
}
pub async fn maintain<P: Platform, S: Storage>(ctx: &AppContext<P, S>) {
    loop {
        Timer::after_secs(1).await;
        if let Some(app) = ctx.phone.borrow_mut().as_mut() {
            app.maintain(ctx)
        }
    }
}
pub async fn run<P: Platform, S: Storage>(
    sd: &Softdevice,
    server: &Server,
    ctx: &AppContext<P, S>,
) {
    #[cfg(feature = "ble-admin")]
    const VERIFIER: [u8; 32] = mcrs_repeater::app::phone_admin::verifier(env!(
        "MCRS_BLE_ADMIN_SHA256",
        "Set a unique admin verifier or disable ble-admin"
    ));
    // Keep the failed-attempt cooldown across connections, never the grant.
    #[cfg(feature = "ble-admin")]
    let mut admin = mcrs_repeater::app::phone_admin::Admin::default();
    #[cfg(feature = "ble-service")]
    let mut changed_pin = false;
    let id = ctx.public_key().await;
    let name = alloc::format!("MeshCore-P1-{:02X}{:02X}", id[0], id[1]);
    let mut scan = alloc::vec![name.len() as u8 + 1, 9];
    scan.extend(name.as_bytes());
    let adv = [
        2, 1, 6, 17, 7, 0x9e, 0xca, 0xdc, 0x24, 0x0e, 0xe5, 0xa9, 0xe0, 0x93, 0xf3, 0xa3, 0xb5, 1,
        0, 0x40, 0x6e,
    ];
    loop {
        let ad = peripheral::ConnectableAdvertisement::ScannableUndirected {
            adv_data: &adv,
            scan_data: &scan,
        };
        let Ok(c) = peripheral::advertise_pairable(sd, ad, &Default::default(), &Pair).await else {
            Timer::after_secs(1).await;
            continue;
        };
        // The phone can also initiate pairing. Never authorize from a request alone.
        let _ = c.request_security();
        ctx.phone.borrow_mut().as_mut().unwrap().reconnect();
        let subscribed = Cell::new(false);
        let queue = RefCell::new(heapless::Deque::<Vec<u8, 244>, 6>::new());
        let overflow = Cell::new(false);
        let events = gatt_server::run(&c, server, |event| match event {
            ServerEvent::Uart(UartEvent::TxCccdWrite { notifications }) => {
                if !notifications {
                    overflow.set(true)
                }
                subscribed.set(notifications)
            }
            ServerEvent::Uart(UartEvent::RxWrite(data)) => {
                if authenticated(&c)
                    && subscribed.get()
                    && queue.borrow_mut().push_back(data).is_err()
                {
                    overflow.set(true)
                }
            }
        });
        let process = async {
            let start = Instant::now();
            let mut tickle = false;
            let mut started = false;
            loop {
                Timer::after_millis(40).await;
                if overflow.get() {
                    break;
                }
                if !authenticated(&c) || !subscribed.get() {
                    #[cfg(feature = "ble-admin")]
                    admin.lock();
                    queue.borrow_mut().clear();
                    if start.elapsed().as_secs() >= 45 {
                        break;
                    }
                    continue;
                }
                let limit = usize::from(c.att_mtu().saturating_sub(3));
                let notify = |bytes: &[u8]| {
                    authenticated(&c)
                        && bytes.len() <= limit
                        && Vec::from_slice(bytes)
                            .is_ok_and(|v| server.uart.tx_notify(&c, &v).is_ok())
                };
                #[cfg(feature = "ble-admin")]
                if !admin.allowed(ctx.platform.now_millis()) {
                    if let Some(app) = ctx.phone.borrow_mut().as_mut() {
                        app.clear_privileged_replies()
                    }
                }
                if started
                    && ctx
                        .phone
                        .borrow_mut()
                        .as_mut()
                        .is_some_and(|app| app.pump(limit, notify))
                {
                    continue;
                }
                let next = queue.borrow_mut().pop_front();
                if let Some(data) = next {
                    #[cfg(feature = "ble-admin")]
                    if let [66, text @ ..] = data.as_slice() {
                        let answer = admin.execute(ctx, text, limit, &VERIFIER).await;
                        if !notify(&answer) {
                            break;
                        }
                        continue;
                    }
                    #[cfg(feature = "ble-service")]
                    if admin.allowed(ctx.platform.now_millis()) {
                        if data.as_slice() == b"\x13reboot" {
                            if ctx.status().outbound_queue_len != 0 {
                                if !notify(&[1, 4]) {
                                    break;
                                }
                                continue;
                            }
                            if notify(&[0]) {
                                Timer::after_millis(250).await;
                                ctx.platform.reboot()
                            }
                            break;
                        }
                        if let [37, a, b, d, e] = data.as_slice() {
                            let pin = u32::from_le_bytes([*a, *b, *d, *e]);
                            if changed_pin || !(100000..=999999).contains(&pin) {
                                if !notify(&[1, 6]) {
                                    break;
                                }
                                continue;
                            }
                            let bytes: [u8; 6] =
                                alloc::format!("{pin:06}").as_bytes().try_into().unwrap();
                            // One allocation per boot, retained for the S140 lifetime.
                            changed_pin = true;
                            if set_passkey(alloc::boxed::Box::leak(alloc::boxed::Box::new(bytes))) {
                                critical_section::with(|cs| BOND.borrow(cs).set(None));
                                let _ = notify(&[0]);
                                Timer::after_millis(250).await;
                                break;
                            }
                            if !notify(&[1, 4]) {
                                break;
                            }
                            continue;
                        }
                    }
                    #[cfg(feature = "ble-admin")]
                    if let [22, _, ..] = data.as_slice() {
                        let repeat = ctx.with_config(|cfg| cfg.repeat_enabled()).await;
                        let mut state = ctx.phone.borrow_mut();
                        let Some(app) = state.as_mut() else { break };
                        let app_mode = app.path_mode();
                        if !app.command(ctx, &data, limit, |bytes| {
                            if bytes.len() != 80 || limit < 82 {
                                return notify(bytes);
                            }
                            let mut info = [0u8; 82];
                            info[..80].copy_from_slice(bytes);
                            info[1] = 14;
                            info[80] = repeat as u8;
                            info[81] = app_mode;
                            notify(&info)
                        }) {
                            break;
                        }
                        continue;
                    }
                    let mut state = ctx.phone.borrow_mut();
                    let Some(app) = state.as_mut() else { break };
                    if data.first() == Some(&1) && data.len() >= 8 {
                        started = true
                    }
                    if data.first() == Some(&10) {
                        tickle = false
                    }
                    #[cfg(feature = "ble-admin")]
                    let ok = app.admin_command(ctx, &data, limit, &admin, notify);
                    #[cfg(not(feature = "ble-admin"))]
                    let ok = app.command(ctx, &data, limit, notify);
                    if !ok {
                        break;
                    }
                } else if started
                    && !tickle
                    && limit >= 80
                    && ctx.phone.borrow().as_ref().is_some_and(|a| a.waiting())
                {
                    tickle = notify(&[0x83])
                } else if started
                    && let Some(frame) = ctx.phone.borrow_mut().as_mut().and_then(|a| a.log_frame())
                {
                    let _ = notify(&frame);
                }
            }
        };
        let _ = embassy_futures::select::select(events, process).await;
        #[cfg(feature = "ble-admin")]
        admin.lock();
        if let Some(app) = ctx.phone.borrow_mut().as_mut() {
            app.disconnect()
        }
        let _ = c.disconnect();
    }
}
