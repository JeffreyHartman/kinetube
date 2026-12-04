use kinetube::thumbs::Iterm2Image;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

fn drawn(img: &Iterm2Image, area: Rect) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));
    img.render(area, &mut buf);
    buf
}

#[test]
fn iterm2_gets_the_original_file_and_scales_it_to_the_area_itself() {
    let img = Iterm2Image::new(b"abc");
    let area = Rect::new(2, 1, 40, 12);
    let buf = drawn(&img, area);
    let seq = buf[(2, 1)].symbol();
    assert!(
        seq.contains("\x1b]1337;File=inline=1;size=3;width=40;height=12;preserveAspectRatio=1;doNotMoveCursor=1:YWJj\x07"),
        "{seq:?}"
    );
}

#[test]
fn the_rest_of_the_area_is_left_to_the_image() {
    let img = Iterm2Image::new(b"abc");
    let buf = drawn(&img, Rect::new(2, 1, 40, 12));
    assert_eq!(buf[(41, 12)].diff_option, CellDiffOption::Skip);
    assert_eq!(buf[(3, 1)].diff_option, CellDiffOption::Skip);
    assert_ne!(buf[(42, 1)].diff_option, CellDiffOption::Skip, "outside the area");
}

#[test]
fn old_text_under_the_image_is_erased_first() {
    let img = Iterm2Image::new(b"abc");
    let seq = drawn(&img, Rect::new(2, 1, 40, 3))[(2, 1)].symbol().to_string();
    let erase = "\x1b[40X\x1b[1B".repeat(3) + "\x1b[3A";
    assert!(seq.starts_with(&erase), "{seq:?}");
}
