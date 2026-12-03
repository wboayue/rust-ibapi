#![allow(clippy::uninlined_format_args)]
use futures::StreamExt;
use ibapi::subscriptions::SubscriptionItemStreamExt;
use ibapi::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    // Connect to IB Gateway or TWS
    let client = Client::connect("127.0.0.1:4002", 100).await?;

    println!("=== Subscribing to Broad Tape News ===");

    // Subscribe to a specific news provider's broad tape
    let provider_code = "BRFG"; // Briefing.com example

    println!("Subscribing to broad tape news from provider: {provider_code}");

    let news_stream = client.broad_tape_news(provider_code).await?;

    println!("Waiting for broad tape news... (Press Ctrl+C to stop)");
    println!("Note: This will show all news from the provider, not limited to specific contracts");

    let mut news_stream = news_stream.filter_data();
    while let Some(result) = news_stream.next().await {
        match result {
            Ok(article) => {
                println!("\n--- Broad Tape News ---");
                match article.time {
                    Some(time) => println!("Time: {time}"),
                    None => println!("Time: unknown"),
                }
                println!("Provider: {}", article.provider_code);
                println!("Article ID: {}", article.article_id);
                println!("Headline: {}", article.headline);
                if let Some(extra_data) = &article.extra_data {
                    println!("Extra data: {}", extra_data);
                }
            }
            Err(e) => {
                eprintln!("Error: {e:?}");
                break;
            }
        }
    }

    Ok(())
}
