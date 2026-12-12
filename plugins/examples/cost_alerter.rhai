// Cost Alerter Plugin
// Monitors spend and sends alerts when thresholds are exceeded
//
// Hooks: on_cost_calculate, on_budget_update, on_complete
// Priority: 60

// Configuration
let CONFIG = #{
    "enabled": true,
    "alert_thresholds": [
        #{ "percent": 50, "message": "50% of budget used" },
        #{ "percent": 75, "message": "75% of budget used - consider reviewing usage" },
        #{ "percent": 90, "message": "90% of budget used - approaching limit" },
        #{ "percent": 100, "message": "Budget exceeded!" }
    ],
    "expensive_request_threshold": 1.0,  // Alert if single request costs more than $1
    "daily_cost_warning": 100.0,         // Alert if daily cost exceeds $100
    "webhook_url": "",                    // Optional webhook for alerts
    "email_alerts": false
};

// Track alerts sent (avoid duplicates)
let ALERTS_SENT = #{};

// Track daily costs
let DAILY_COSTS = #{};

// Helper: Get today's date as string
fn today() {
    // Simplified - in production use proper date
    "2024-01-01"
}

// Helper: Send alert
fn send_alert(alert_type, message, ctx) {
    print(`[COST ALERT] ${alert_type}: ${message}`);
    
    // Add alert to metadata for webhook system
    if ctx.metadata["alerts"] == () {
        ctx.metadata["alerts"] = [];
    }
    ctx.metadata["alerts"].push(#{
        "type": alert_type,
        "message": message,
        "timestamp": ctx.request.timestamp,
        "user_id": ctx.request.user_id,
        "model": ctx.request.model,
        "cost": ctx.cost.total
    });
    
    // If webhook configured, set flag for webhook plugin
    if CONFIG.webhook_url != "" {
        ctx.metadata["send_webhook"] = true;
        ctx.metadata["webhook_url"] = CONFIG.webhook_url;
    }
}

// on_cost_calculate hook - check for expensive requests
fn on_cost_calculate(ctx) {
    if !CONFIG.enabled {
        return ctx;
    }
    
    let cost = ctx.cost.total;
    if cost == () {
        return ctx;
    }
    
    // Check if this is an expensive request
    if cost > CONFIG.expensive_request_threshold {
        send_alert(
            "expensive_request",
            `Single request cost $${cost} (threshold: $${CONFIG.expensive_request_threshold})`,
            ctx
        );
    }
    
    ctx
}

// on_budget_update hook - check budget thresholds
fn on_budget_update(ctx) {
    if !CONFIG.enabled {
        return ctx;
    }
    
    let budget_used = ctx.budget.used;
    let budget_limit = ctx.budget.limit;
    
    if budget_limit == () || budget_limit == 0 {
        return ctx;
    }
    
    let percent_used = (budget_used / budget_limit) * 100;
    let user_id = ctx.request.user_id;
    if user_id == () {
        user_id = "global";
    }
    
    // Check each threshold
    for threshold in CONFIG.alert_thresholds {
        if percent_used >= threshold.percent {
            let alert_key = `${user_id}:${threshold.percent}`;
            
            // Only send each threshold alert once
            if ALERTS_SENT[alert_key] == () {
                ALERTS_SENT[alert_key] = true;
                send_alert(
                    "budget_threshold",
                    `${threshold.message} - User: ${user_id}, Used: $${budget_used}/$${budget_limit}`,
                    ctx
                );
            }
        }
    }
    
    ctx
}

// on_complete hook - track daily costs
fn on_complete(ctx) {
    if !CONFIG.enabled {
        return ctx;
    }
    
    let cost = ctx.cost.total;
    if cost == () || cost == 0 {
        return ctx;
    }
    
    // Update daily cost
    let date = today();
    let current = DAILY_COSTS[date];
    if current == () {
        current = 0.0;
    }
    DAILY_COSTS[date] = current + cost;
    
    // Check daily warning threshold
    if DAILY_COSTS[date] > CONFIG.daily_cost_warning {
        let alert_key = `daily:${date}`;
        if ALERTS_SENT[alert_key] == () {
            ALERTS_SENT[alert_key] = true;
            send_alert(
                "daily_cost",
                `Daily cost exceeded $${CONFIG.daily_cost_warning} - Total: $${DAILY_COSTS[date]}`,
                ctx
            );
        }
    }
    
    ctx
}
