// A/B Testing Plugin
// Routes requests to different deployments based on user segments
//
// Hooks: on_route
// Priority: 50 (runs before routing decision)

// Configuration - define your experiments
let EXPERIMENTS = #{
    // Experiment 1: Test new model version
    "model_upgrade": #{
        "enabled": true,
        "control_percent": 80,  // 80% go to control (existing model)
        "treatment_deployments": ["gpt-4-turbo"],  // New model to test
        "control_deployments": ["gpt-4"],          // Existing model
        "target_users": []  // Empty = all users, or specify user IDs
    },
    // Experiment 2: Test different provider
    "provider_comparison": #{
        "enabled": false,
        "control_percent": 50,
        "treatment_deployments": ["anthropic/claude-3-opus"],
        "control_deployments": ["openai/gpt-4"]
    }
};

// Track experiment assignments
let ASSIGNMENTS = #{};

// Helper: Generate consistent hash for user
fn user_hash(user_id, experiment_name) {
    // Simple hash - in production use proper hashing
    let hash = 0;
    let str = `${user_id}-${experiment_name}`;
    for char in str.chars() {
        hash = ((hash * 31) + char.to_int()) % 10000;
    }
    hash
}

// Helper: Check if user is in treatment group
fn is_treatment(user_id, experiment) {
    let hash = user_hash(user_id, experiment.name);
    let threshold = experiment.control_percent * 100;  // 0-10000 range
    hash >= threshold
}

// on_route hook - modify routing decision
fn on_route(ctx) {
    let user_id = ctx.request.user_id;
    let model = ctx.request.model;
    
    // Skip if no user ID (can't do consistent assignment)
    if user_id == () {
        return ctx;
    }
    
    // Check each experiment
    for exp_name in EXPERIMENTS.keys() {
        let exp = EXPERIMENTS[exp_name];
        
        // Skip disabled experiments
        if !exp.enabled {
            continue;
        }
        
        // Check if experiment targets this user
        if exp.target_users.len() > 0 {
            let found = false;
            for target in exp.target_users {
                if target == user_id {
                    found = true;
                    break;
                }
            }
            if !found {
                continue;
            }
        }
        
        // Determine group assignment
        let in_treatment = is_treatment(user_id, exp);
        let group = if in_treatment { "treatment" } else { "control" };
        
        // Record assignment in metadata for analytics
        ctx.metadata[`experiment_${exp_name}`] = group;
        
        // Modify routing if in treatment
        if in_treatment {
            // Set preferred deployments
            ctx.routing.preferred_deployments = exp.treatment_deployments;
            ctx.routing.reason = `ab_test_${exp_name}_treatment`;
            
            print(`[A/B] User ${user_id} assigned to ${exp_name} treatment group`);
        } else {
            ctx.routing.preferred_deployments = exp.control_deployments;
            ctx.routing.reason = `ab_test_${exp_name}_control`;
            
            print(`[A/B] User ${user_id} assigned to ${exp_name} control group`);
        }
        
        // Only apply first matching experiment
        break;
    }
    
    ctx
}

// on_complete hook - log experiment results for analytics
fn on_complete(ctx) {
    // Check if this request was part of an experiment
    for key in ctx.metadata.keys() {
        if key.starts_with("experiment_") {
            let exp_name = key.sub_string(11);  // Remove "experiment_" prefix
            let group = ctx.metadata[key];
            let success = ctx.error.code == ();
            let latency = ctx.response.latency_ms;
            
            // Log for analytics pipeline
            print(`[A/B RESULT] experiment=${exp_name} group=${group} success=${success} latency=${latency}ms`);
        }
    }
    
    ctx
}
