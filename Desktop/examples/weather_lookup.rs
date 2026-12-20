//! Run the widget's live lookup on a worker thread.
#[allow(dead_code)]
#[path = "../src/widget_data.rs"]
mod widget_data;

fn main() -> Result<(), String> {
    let query = std::env::args().nth(1).unwrap_or_else(|| "金华".into());
    std::thread::spawn(move || {
        let results = widget_data::search(&query)?;
        for place in &results {
            println!("{} ({}, {})", place.name, place.lat, place.lon);
        }
        let first = results.first().ok_or("no matching city")?;
        let data = widget_data::forecast(first.lat, first.lon)?;
        println!(
            "{}°C, {} hours",
            data["temperature"],
            data["hours"].as_array().map_or(0, Vec::len)
        );
        Ok(())
    })
    .join()
    .expect("lookup worker")
}
