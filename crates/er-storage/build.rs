// Без этого cargo не заметит новый файл миграции.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
