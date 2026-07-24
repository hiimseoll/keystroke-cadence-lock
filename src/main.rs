
//    Author: hiimseoll (@outlook.kr)
//    Date: 2026.07.24.
//    Repo: keystroke-cadence-lock

#![no_std]
#![no_main]

use panic_halt as _;
//use core::sync::atomic::{AtomicU32, Ordering};
use portable_atomic::{AtomicU32, Ordering};
use cortex_m::peripheral::syst::SystClkSource;
use cortex_m_rt::{entry, exception};
use atsamd_hal::{
    clock::GenericClockController,
    gpio::{DynPin, Pins},
    pac::{CorePeripherals, Peripherals},
    prelude::*,
};

const ROWS: usize = 4;
const COLS: usize = 4;
const DEBOUNCE_MS: u32 = 15;
const PIN_LEN: usize = 4;

const KEYMAP: [[char; COLS]; ROWS] = [
    ['1', '2', '3', 'A'],
    ['4', '5', '6', 'B'],
    ['7', '8', '9', 'C'],
    ['*', '0', '#', 'D'],
];

// --- SysTick 기반 millis() ---
static MILLIS: AtomicU32 = AtomicU32::new(0);

#[exception]
fn SysTick() {
    MILLIS.fetch_add(1, Ordering::Relaxed);
}

fn millis() -> u32 {
    MILLIS.load(Ordering::Relaxed)
}

fn init_systick(syst: &mut cortex_m::peripheral::SYST, sysclk_hz: u32) {
    syst.set_clock_source(SystClkSource::Core);
    syst.set_reload(sysclk_hz / 1000 - 1); // 1ms마다 tick
    syst.clear_current();
    syst.enable_counter();
    syst.enable_interrupt();
}

#[entry]
fn main() -> ! {
    let mut peripherals = Peripherals::take().unwrap();
    let mut core = CorePeripherals::take().unwrap();

    let mut clocks = GenericClockController::with_external_32kosc(
        peripherals.GCLK,
        &mut peripherals.PM,
        &mut peripherals.SYSCTRL,
        &mut peripherals.NVMCTRL,
    );
    //  let sysclk_hz = clocks.gclk0().freq().0; // 보통 48_000_000
    let sysclk_hz: u32 = 48_000_000;

    init_systick(&mut core.SYST, sysclk_hz);

    let pins = Pins::new(peripherals.PORT);

    let mut led = pins.pa17.into_push_pull_output();
    let _ = led.set_low();
    let mut led_state = false;

    let mut row_pins: [DynPin; ROWS] = [
        pins.pa11.into_push_pull_output().into(),
        pins.pa08.into_push_pull_output().into(),
        pins.pa09.into_push_pull_output().into(),
        pins.pb08.into_push_pull_output().into(),
    ];
    for row in row_pins.iter_mut() {
        let _ = row.set_low();
    }

    let col_pins: [DynPin; COLS] = [
        pins.pa06.into_pull_down_input().into(),
        pins.pa05.into_pull_down_input().into(),
        pins.pa07.into_pull_down_input().into(),
        pins.pb09.into_pull_down_input().into(),
    ];

    let mut press_ts: [u32; PIN_LEN] = [0; PIN_LEN];
    let mut release_ts: [u32; PIN_LEN] = [0; PIN_LEN];
    let mut key_count = 0;

    let mut last_key: Option<char> = None;
    let mut candidate_key: Option<char> = None;
    let mut candidate_since: u32 = 0;

    loop {
        let scanned = scan_matrix(&mut row_pins, &col_pins);
        let now = millis();

        // --- 디바운스 (RP2040 버전과 동일 로직, ms 단위로만 변경) ---
        match scanned {
            Some(k) if candidate_key == Some(k) => {
                if last_key != Some(k) && now.wrapping_sub(candidate_since) >= DEBOUNCE_MS {
                    last_key = Some(k);
                    if key_count < PIN_LEN {
                        press_ts[key_count] = candidate_since;
                    }
                    led_state = !led_state;
                    if led_state {
                        let _ = led.set_high();
                    } else {
                        let _ = led.set_low();
                    }
                }
            }
            Some(k) => {
                candidate_key = Some(k);
                candidate_since = now;
            }
            None => {
                if last_key.is_some() && key_count < PIN_LEN {
                    release_ts[key_count] = now;
                    key_count += 1;
                }
                last_key = None;
                candidate_key = None;
            }
        }

        if key_count == PIN_LEN {
            let mut intervals = [0u32; PIN_LEN - 1];
            let mut dwells = [0u32; PIN_LEN];
            for i in 0..PIN_LEN {
                dwells[i] = release_ts[i].wrapping_sub(press_ts[i]);
                if i > 0 {
                    intervals[i - 1] = press_ts[i].wrapping_sub(press_ts[i - 1]);
                }
            }
            // TODO: intervals/dwells → 정규화 → UART 전송 or 추론 함수 호출
            key_count = 0;
        }
    }
   /*
        let _ = led.set_high();
        cortex_m::asm::delay(8_000_000);
        let _ = led.set_low();
        cortex_m::asm::delay(8_000_000);
    }*/
}

fn scan_matrix(row_pins: &mut [DynPin; ROWS], col_pins: &[DynPin; COLS]) -> Option<char> {
    for (r, row) in row_pins.iter_mut().enumerate() {
        let _ = row.set_high();
        cortex_m::asm::delay(2_000); // 대략 수십 us, sysclk에 맞춰 조정

        for (c, col) in col_pins.iter().enumerate() {
            if col.is_high().unwrap_or(false){
                let _ = row.set_low();
                return Some(KEYMAP[r][c]);
            }
        }
        let _ = row.set_low();
    }
    None
}