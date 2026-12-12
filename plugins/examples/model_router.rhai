// Custom Model Router Plugin
// Routes certain users to specific models based on rules

fn on_route(context) {
    let model = context.request.model;
    let user_id = context.user_id;

    // VIP users get upgraded to better models
    if user_id != () {
        if starts_with(user_id, "vip-") {
            if model == "gpt-3.5-turbo" {
                log_info(`Upgrading VIP user ${user_id} from ${model} to gpt-4`);
                context.request.model = "gpt-4";
            }
        }
    }

    // Time-based routing (send to cheaper models during off-peak)
    let hour = now() % 86400000 / 3600000; // Get hour of day
    if hour >= 1 && hour <= 6 { // 1 AM - 6 AM
        if model == "gpt-4" {
            log_info("Off-peak hours: routing gpt-4 to gpt-3.5-turbo");
            context.request.model = "gpt-3.5-turbo";

            // Add metadata to track this decision
            context.metadata.auto_downgrade = true;
        }
    }

    context
}

fn on_response(context) {
    // If we auto-downgraded, add a note to the response metadata
    if context.metadata.auto_downgrade == true {
        log_debug("Request was auto-downgraded during off-peak hours");
    }

    context
}
