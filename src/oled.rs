
/*
   Author: hiimseoll
   Date: 2026.07.27.
*/

//! SSD1306 0.96인치 OLED. `Ssd1306<DI, ...>`가 인터페이스(DI) 타입에 대해 제네릭이라,
//! SPI/I2C 어느 쪽으로 연결하든 이 파일은 그대로 재사용된다 (버스 초기화와 interface
//! 생성 부분만 main.rs에서 바뀐다).

use display_interface::DisplayError;
use embedded_graphics::mono_font::ascii::FONT_6X10;
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::BinaryColor;
use embedded_graphics::prelude::*;
use embedded_graphics::text::{Baseline, Text};
use ssd1306::mode::BufferedGraphicsMode;
use ssd1306::prelude::*;
use ssd1306::Ssd1306;

pub type Oled<DI> = Ssd1306<DI, DisplaySize128x64, BufferedGraphicsMode<DisplaySize128x64>>;

pub fn init_display<DI>(interface: DI) -> Result<Oled<DI>, DisplayError>
where
    DI: WriteOnlyDataCommand,
{
    let mut display = Ssd1306::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    display.init()?;
    display.clear(BinaryColor::Off)?;
    display.flush()?;
    Ok(display)
}

pub fn render_lines<DI>(display: &mut Oled<DI>, line1: &str, line2: &str) -> Result<(), DisplayError>
where
    DI: WriteOnlyDataCommand,
{
    display.clear(BinaryColor::Off)?;

    let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    Text::with_baseline(line1, Point::new(0, 0), style, Baseline::Top).draw(display)?;
    Text::with_baseline(line2, Point::new(0, 16), style, Baseline::Top).draw(display)?;

    display.flush()
}