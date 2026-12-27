//! Standalone native drop-target host. Only synthetic temporary files are accepted.
mod panels;

use std::{error::Error, rc::Rc};

fn main() -> Result<(), Box<dyn Error>> {
    if !std::env::args().any(|arg| arg == "--confirm-drag") {
        return Err("pass --confirm-drag to open the native panel demonstration".into());
    }
    let temp = tempfile::tempdir()?;
    let model = Rc::new(panels::Model::new(temp.path())?);
    panels::run(model)?;
    temp.close()?;
    Ok(())
}
