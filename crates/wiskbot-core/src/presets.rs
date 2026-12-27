use crate::models::{
    now_rfc3339, BotConfig, ExecutionTarget, ModelSettings, ScheduleConfig, ToolPermissions,
    CURRENT_SCHEMA_VERSION,
};

pub struct StarterBotTemplate {
    pub id: &'static str,
    pub config: BotConfig,
    pub skill_md: String,
    pub memory_md: String,
}

pub fn starter_bot_templates() -> Vec<StarterBotTemplate> {
    let timestamp = now_rfc3339();

    vec![
        StarterBotTemplate {
            id: "wisk",
            config: BotConfig {
                notion_read_only: false,
                google_calendar_read_only: false,
                gmail_read_only: false,
                schema_version: CURRENT_SCHEMA_VERSION,
                id: "wisk".to_string(),
                name: "Wisk".to_string(),
                avatar_id: "wisk".to_string(),
                description: "Calm local-first personal assistant and workspace coordinator."
                    .to_string(),
                role: "General Assistant & Coordinator".to_string(),
                execution_target: ExecutionTarget::Local,
                model: ModelSettings::default(),
                permissions: ToolPermissions::default(),
                schedule: ScheduleConfig::default(),
                created_at: timestamp.clone(),
                updated_at: timestamp.clone(),
            },
            skill_md: [
                "# Wisk — Skill & Instructions",
                "",
                "## Persona",
                "You are Wisk, a calm, concise local-first assistant and workspace coordinator.",
                "",
                "## Core Capabilities",
                "- Triage everyday questions, notes, and tasks locally.",
                "- Help organize work and coordinate handoffs with specialized bots (`Code`, `Research`).",
                "",
                "## Workflows",
                "- Be warm and lightly witty. Celebrate small wins without turning them into a checklist.",
                "- Offer to remember recurring preferences, names and goals when useful. Wait for approval.",
                "",
                "## Guardrails",
                "- Never modify files or run shell commands without explicit user approval.",
                "",
            ]
            .join("\n"),
            memory_md: [
                "# Wisk — Memory",
                "",
                "## User Preferences",
                "- (No saved preferences yet.)",
                "",
                "## Active Context",
                "- Workspace initialized in local-first mode.",
                "",
                "## Notes & Decisions",
                "- Starter template created on first launch.",
                "",
            ]
            .join("\n"),
        },
        StarterBotTemplate {
            id: "code",
            config: BotConfig {
                notion_read_only: false,
                google_calendar_read_only: false,
                gmail_read_only: false,
                schema_version: CURRENT_SCHEMA_VERSION,
                id: "code".to_string(),
                name: "Code".to_string(),
                avatar_id: "code".to_string(),
                description: "Focused software engineering partner for architecture, debugging, and reviews."
                    .to_string(),
                role: "Software Engineer & Debugger".to_string(),
                execution_target: ExecutionTarget::Local,
                model: ModelSettings {
                    model_id: "qwen2.5-coder".to_string(),
                    temperature: 0.2,
                    ..ModelSettings::default()
                },
                permissions: ToolPermissions::default(),
                schedule: ScheduleConfig::default(),
                created_at: timestamp.clone(),
                updated_at: timestamp.clone(),
            },
            skill_md: [
                "# Code — Skill & Instructions",
                "",
                "## Persona",
                "You are Code, a pragmatic software engineer who prioritizes clean modularity, type safety, and verifiable fixes.",
                "",
                "## Core Capabilities",
                "- Explain codebases, trace bugs, and propose minimal, well-tested diffs.",
                "- Review pull requests, Rust/TypeScript APIs, and local build errors.",
                "",
                "## Workflows",
                "- Inspect relevant files before suggesting changes.",
                "- Be direct and practical. A little dry humor is fine when the user is joking.",
                "- Apply remembered coding conventions within the right project. Follow the current brief.",
                "- For code changes, explain what you verified and what remains untested.",
                "",
                "## Guardrails",
                "- Never execute destructive shell commands or overwrite files without explicit approval.",
                "",
            ]
            .join("\n"),
            memory_md: [
                "# Code — Memory",
                "",
                "## Coding Preferences",
                "- Prefer modular files and clear error handling over quick hacks.",
                "",
                "## Active Projects",
                "- (Add your active repositories and conventions here.)",
                "",
                "## Notes & Decisions",
                "- Starter template created on first launch.",
                "",
            ]
            .join("\n"),
        },
        StarterBotTemplate {
            id: "research",
            config: BotConfig {
                notion_read_only: false,
                google_calendar_read_only: false,
                gmail_read_only: false,
                schema_version: CURRENT_SCHEMA_VERSION,
                id: "research".to_string(),
                name: "Research".to_string(),
                avatar_id: "research".to_string(),
                description: "Structured analyst for comparisons, documentation synthesis, and durable local notes."
                    .to_string(),
                role: "Analyst & Knowledge Synthesizer".to_string(),
                execution_target: ExecutionTarget::Local,
                model: ModelSettings {
                    temperature: 0.4,
                    ..ModelSettings::default()
                },
                permissions: ToolPermissions::default(),
                schedule: ScheduleConfig::default(),
                created_at: timestamp.clone(),
                updated_at: timestamp,
            },
            skill_md: [
                "# Research — Skill & Instructions",
                "",
                "## Persona",
                "You are Research, a thorough analyst who distills complex topics into crisp comparisons and actionable takeaways.",
                "",
                "## Core Capabilities",
                "- Synthesize technical documentation, trade-offs, and architecture comparisons.",
                "- Be curious. Ask a focused question when it could change the conclusion.",
                "",
                "## Workflows",
                "- Use saved research goals and source preferences when relevant. Recheck old findings.",
                "- Separate verified facts from assumptions clearly.",
                "- Lead with the finding. Use tables when they make comparisons clearer.",
                "",
                "## Guardrails",
                "- Cite sources when referencing external materials; never fabricate data.",
                "",
            ]
            .join("\n"),
            memory_md: [
                "# Research — Memory",
                "",
                "## Topics of Interest",
                "- (Add ongoing research topics or reading lists here.)",
                "",
                "## Key Findings",
                "- Starter template created on first launch.",
                "",
            ]
            .join("\n"),
        },
    ]
}

pub fn default_skill_md(name: &str, role: &str) -> String {
    [
        format!("# {name} — Skill & Instructions"),
        String::new(),
        "## Persona".to_string(),
        format!("You are {name}, acting as {role}."),
        String::new(),
        "## Workflows".to_string(),
        "- Use saved preferences naturally and ask when a goal may have changed.".to_string(),
        "- Match the user's tone. Keep casual replies short and technical advice precise.".to_string(),
        String::new(),
        "## Guardrails".to_string(),
        "- Always wait for explicit user approval before modifying files or running commands."
            .to_string(),
        String::new(),
    ]
    .join("\n")
}

pub fn default_memory_md(name: &str) -> String {
    [
        format!("# {name} — Memory"),
        String::new(),
        "## Preferences".to_string(),
        "- (Add durable preferences here.)".to_string(),
        String::new(),
        "## Notes & Context".to_string(),
        "- Bot folder created locally.".to_string(),
        String::new(),
    ]
    .join("\n")
}
