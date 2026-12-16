#[allow(deprecated)]
use rmcp::model::{
    CreateMessageRequestParams, ImageContent, Role, SamplingContent, SamplingMessage,
    SamplingMessageContentBlock,
};
use rmcp::service::{Peer, RoleServer};

use crate::agents::AgentError;
use crate::board::ImageAttachment;

/// Returns true if the connected MCP peer advertises `sampling` capability.
#[allow(deprecated)]
pub fn peer_supports_sampling(peer: &Peer<RoleServer>) -> bool {
    peer.peer_info()
        .is_some_and(|info| info.capabilities.sampling.is_some())
}

/// Requests a live reply / context-aware answer from an MCP 2.0 client via `sampling/createMessage`.
#[allow(deprecated)]
pub async fn request_sampling_reply(
    peer: &Peer<RoleServer>,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
) -> Result<String, AgentError> {
    request_sampling_reply_with_images(peer, system_prompt, user_prompt, &[], max_tokens).await
}

/// Requests a multimodal MCP 2.0 `sampling/createMessage` reply including attached images.
#[allow(deprecated)]
pub async fn request_sampling_reply_with_images(
    peer: &Peer<RoleServer>,
    system_prompt: &str,
    user_prompt: &str,
    images: &[ImageAttachment],
    max_tokens: u32,
) -> Result<String, AgentError> {
    if !peer_supports_sampling(peer) {
        return Err(AgentError::Sampling(
            "connected peer does not advertise sampling capability".into(),
        ));
    }

    let message = if images.is_empty() {
        SamplingMessage::new(Role::User, SamplingMessageContentBlock::text(user_prompt))
    } else {
        let mut blocks = vec![SamplingMessageContentBlock::text(user_prompt)];
        for img in images {
            blocks.push(SamplingMessageContentBlock::Image(ImageContent::new(
                img.data_base64.clone(),
                img.mime_type.clone(),
            )));
        }
        SamplingMessage::new_multiple(Role::User, blocks)
    };

    let params = CreateMessageRequestParams::new(vec![message], max_tokens)
        .with_system_prompt(system_prompt);

    let result = peer
        .create_message(params)
        .await
        .map_err(|e| AgentError::Sampling(e.to_string()))?;

    let text = match result.message.content {
        SamplingContent::Single(SamplingMessageContentBlock::Text(t)) => t.text,
        SamplingContent::Multiple(blocks) => blocks
            .into_iter()
            .filter_map(|b| match b {
                SamplingMessageContentBlock::Text(t) => Some(t.text),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };

    Ok(text)
}
