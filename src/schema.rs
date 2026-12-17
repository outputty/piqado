diesel::table! {
    boards (board_id) {
        board_id -> Text,
        workspace_key -> Text,
        workspace_dir -> Text,
        session_id -> Nullable<Text>,
        hide_answered -> Integer,
        summary_json -> Text,
        updated_at -> Text,
        archived_at -> Nullable<Text>,
    }
}

diesel::table! {
    sections (board_id, name) {
        board_id -> Text,
        position -> Integer,
        name -> Text,
        preamble -> Nullable<Text>,
        messages_json -> Text,
    }
}

diesel::table! {
    questions (board_id, code) {
        board_id -> Text,
        position -> Integer,
        code -> Text,
        parent_code -> Nullable<Text>,
        section_name -> Nullable<Text>,
        status -> Text,
        question -> Text,
        payload_json -> Text,
    }
}

diesel::table! {
    checkpoints (id) {
        id -> Integer,
        board_id -> Text,
        seq -> Integer,
        kind -> Text,
        summary -> Text,
        created_at -> Text,
        snapshot_json -> Text,
    }
}

diesel::table! {
    v2_projects (id) {
        id -> Text,
        name -> Text,
        repo_root -> Nullable<Text>,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    v2_sessions (id) {
        id -> Text,
        project_id -> Text,
        name -> Nullable<Text>,
        active_task_id -> Nullable<Text>,
        status -> Text,
        last_seen_at -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    v2_tasks (id) {
        id -> Text,
        project_id -> Text,
        title -> Text,
        status -> Text,
        hide_answered -> Integer,
        questions_json -> Text,
        sections_json -> Text,
        summary_json -> Text,
        created_at -> Text,
        updated_at -> Text,
    }
}

diesel::table! {
    v2_task_checkpoints (id) {
        id -> Integer,
        task_id -> Text,
        seq -> Integer,
        kind -> Text,
        summary -> Text,
        created_at -> Text,
        snapshot_json -> Nullable<Text>,
    }
}

diesel::table! {
    v2_todos (id) {
        id -> Text,
        project_id -> Text,
        task_id -> Text,
        parent_id -> Nullable<Text>,
        kind -> Text,
        subject -> Text,
        status -> Text,
        plan -> Nullable<Text>,
        summary -> Nullable<Text>,
        code_example -> Nullable<Text>,
        blocked_by_json -> Text,
        blocked_reason -> Nullable<Text>,
        pr_url -> Nullable<Text>,
        external_provider -> Nullable<Text>,
        external_id -> Nullable<Text>,
        external_url -> Nullable<Text>,
        external_etag -> Nullable<Text>,
        sync_state -> Text,
        last_synced_at -> Nullable<Text>,
        created_at -> Text,
        updated_at -> Text,
        description -> Nullable<Text>,
        active_form -> Nullable<Text>,
        owner -> Nullable<Text>,
        steered_by_user -> Integer,
        metadata_json -> Nullable<Text>,
    }
}

diesel::table! {
    v2_sync_cursors (project_id, provider) {
        project_id -> Text,
        provider -> Text,
        cursor -> Nullable<Text>,
        updated_at -> Text,
    }
}

diesel::joinable!(sections -> boards (board_id));
diesel::joinable!(questions -> boards (board_id));
diesel::joinable!(checkpoints -> boards (board_id));
diesel::joinable!(v2_sessions -> v2_projects (project_id));
diesel::joinable!(v2_tasks -> v2_projects (project_id));
diesel::joinable!(v2_task_checkpoints -> v2_tasks (task_id));
diesel::joinable!(v2_todos -> v2_projects (project_id));
diesel::joinable!(v2_todos -> v2_tasks (task_id));
diesel::joinable!(v2_sync_cursors -> v2_projects (project_id));

diesel::allow_tables_to_appear_in_same_query!(
    boards,
    sections,
    questions,
    checkpoints,
    v2_projects,
    v2_sessions,
    v2_tasks,
    v2_task_checkpoints,
    v2_todos,
    v2_sync_cursors,
);
