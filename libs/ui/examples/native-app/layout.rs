use dialog_layout::win32::{Dialog, button};

fn main() -> Result<(), dialog_layout::Error> {
    Dialog::new(101, "Sample", 120).compile_app(button(2, "Close").padding(6))
}
