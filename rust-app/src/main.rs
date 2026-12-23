//! Desktop entry: the same UI as the TV, for fast PC iteration.

use slint::ComponentHandle;

fn main() {
    hightv_app::create_ui(hightv_app::INDEX_URL, None, None).run().unwrap();
}
