// Cost Optimizer Plugin
// Applies discounts and adjusts costs based on usage patterns

fn on_cost_calculate(context) {
    if context.cost == () {
        return context;
    }

    let original_cost = context.cost.total_cost;
    let user_id = context.user_id;

    // Apply volume discount
    let tokens = context.cost.input_tokens + context.cost.output_tokens;
    let discount = 0.0;

    if tokens > 10000 {
        discount = 0.1;  // 10% discount for large requests
        log_info(`Applying 10% volume discount for ${tokens} tokens`);
    }

    // Apply VIP discount
    if user_id != () && starts_with(user_id, "vip-") {
        discount += 0.15;  // Additional 15% VIP discount
        log_info(`Applying VIP discount for user ${user_id}`);
    }

    // Calculate discounted cost
    if discount > 0.0 {
        let discounted_cost = original_cost * (1.0 - discount);
        context.cost.total_cost = discounted_cost;

        // Store discount in metadata
        context.metadata.discount_applied = discount;
        context.metadata.original_cost = original_cost;
        context.metadata.savings = original_cost - discounted_cost;

        log_info(`Cost reduced from $${original_cost} to $${discounted_cost} (saved $${original_cost - discounted_cost})`);
    }

    context
}

fn on_budget_check(context) {
    // Allow VIP users to exceed normal limits
    if context.user_id != () && starts_with(context.user_id, "vip-") {
        if context.budget != () {
            let original_limit = context.budget.limit;
            context.budget.limit = original_limit * 2.0;  // Double the limit for VIPs

            log_debug(`Extended budget limit for VIP user from $${original_limit} to $${context.budget.limit}`);
        }
    }

    context
}
