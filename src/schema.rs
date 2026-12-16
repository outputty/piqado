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

diesel::joinable!(sections -> boards (board_id));
diesel::joinable!(questions -> boards (board_id));
diesel::joinable!(checkpoints -> boards (board_id));

diesel::allow_tables_to_appear_in_same_query!(boards, sections, questions, checkpoints,);
