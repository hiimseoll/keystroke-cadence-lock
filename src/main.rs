
/*
    Author: hiimseoll
    Date: 2026.07.27.

 */
#![no_std]
#![no_main]

use cyw43::aligned_bytes;
use cyw43_pio::{DEFAULT_CLOCK_DIVIDER, PioSpi};
use embassy_executor::Spawner;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, PIO0};
use embassy_rp::pio::{InterruptHandler as PioInterruptHandler, Pio};
use embassy_rp::{bind_interrupts, dma};
use embassy_time::{Duration, Instant, Timer};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => PioInterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>;
});

#[defmt::panic_handler]
fn panic() -> ! {
    panic_probe::hard_fault();
}

const ROWS: usize = 4;
const COLS: usize = 4;
const DEBOUNCE_MS: u64 = 15;
const PIN_LEN: usize = 4;

const KEYMAP: [[char; COLS]; ROWS] = [
    ['1', '2', '3', 'A'],
    ['4', '5', '6', 'B'],
    ['7', '8', '9', 'C'],
    ['*', '0', '#', 'D'],
];

#[embassy_executor::task]
async fn cyw43_task(
    runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>, cyw43::Cyw43439>,
) -> ! {
    runner.run().await
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let fw = aligned_bytes!("../cyw43-firmware/43439A0.bin");
    let clm = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");
    let nvram = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin");

    let pwr = Output::new(p.PIN_23, Level::Low);
    let cs = Output::new(p.PIN_25, Level::High);
    let mut pio = Pio::new(p.PIO0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        DEFAULT_CLOCK_DIVIDER,
        pio.irq0,
        cs,
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
        dma::Channel::new(p.DMA_CH1, Irqs),
    );

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (_net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw, nvram).await;
    spawner.spawn(cyw43_task(runner).unwrap());

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::PowerSave)
        .await;

    // --- 키패드 ---
    let mut row_pins = [
        Output::new(p.PIN_20, Level::Low),
        Output::new(p.PIN_21, Level::Low),
        Output::new(p.PIN_22, Level::Low),
        Output::new(p.PIN_26, Level::Low),
    ];

    let col_pins = [
        Input::new(p.PIN_19, Pull::Down),
        Input::new(p.PIN_18, Pull::Down),
        Input::new(p.PIN_17, Pull::Down),
        Input::new(p.PIN_16, Pull::Down),
    ];

    let mut press_ts: [u64; PIN_LEN] = [0; PIN_LEN];
    let mut release_ts: [u64; PIN_LEN] = [0; PIN_LEN];
    let mut key_count = 0;

    let mut last_key: Option<char> = None;
    let mut candidate_key: Option<char> = None;
    let mut candidate_since: u64 = 0;
    let mut led_state = false;

    loop {
        let scanned = scan_matrix(&mut row_pins, &col_pins).await;
        let now = Instant::now().as_millis();

        match scanned {
            Some(k) if candidate_key == Some(k) => {
                if last_key != Some(k) && now.wrapping_sub(candidate_since) >= DEBOUNCE_MS {
                    last_key = Some(k);
                    if key_count < PIN_LEN {
                        press_ts[key_count] = candidate_since;
                    }
                    led_state = !led_state;
                    control.gpio_set(0, led_state).await;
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
            let mut intervals = [0u64; PIN_LEN - 1];
            let mut dwells = [0u64; PIN_LEN];
            for i in 0..PIN_LEN {
                dwells[i] = release_ts[i].wrapping_sub(press_ts[i]);
                if i > 0 {
                    intervals[i - 1] = press_ts[i].wrapping_sub(press_ts[i - 1]);
                }
            }
            // TODO: intervals/dwells 처리 (UART 출력 or 추론)
            key_count = 0;
        }

        Timer::after(Duration::from_micros(200)).await;
    }
}

async fn scan_matrix(
    row_pins: &mut [Output<'static>; ROWS],
    col_pins: &[Input<'static>; COLS],
) -> Option<char> {
    for (r, row) in row_pins.iter_mut().enumerate() {
        row.set_high();
        Timer::after(Duration::from_micros(5)).await;

        for (c, col) in col_pins.iter().enumerate() {
            if col.is_high() {
                row.set_low();
                return Some(KEYMAP[r][c]);
            }
        }
        row.set_low();
    }
    None
}