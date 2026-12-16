use rmcp::model::{
    GetSkillResult, ListResourcesResult, ListSkillsResult, ReadResourceDirectoryResult,
    ReadResourceResponse, ReadResourceResult, Resource, ResourceContents, Skill, SkillFrontmatter,
    SkillResource, SkillResources, DIRECTORY_MIME_TYPE,
};
use rmcp::ErrorData as McpError;

use crate::services::{BundledSkill, SkillFileEntry, SkillService};

pub fn to_mcp_skill(skill: &BundledSkill) -> Skill {
    let frontmatter = SkillFrontmatter::new(skill.name.clone(), skill.description.clone());
    let files = skill
        .files
        .iter()
        .map(|f| SkillResource::new(f.uri.clone(), f.digest.clone(), f.size))
        .collect();
    Skill::new(skill.uri.clone(), frontmatter, SkillResources::Files(files))
}

pub fn list_skills(service: &SkillService) -> ListSkillsResult {
    let skills = service.list().iter().map(to_mcp_skill).collect();
    ListSkillsResult::with_all_items(skills)
}

pub fn get_skill(service: &SkillService, uri: &str) -> Result<GetSkillResult, McpError> {
    let skill = service
        .get_by_uri(uri)
        .ok_or_else(|| McpError::invalid_params(format!("unknown skill URI: {uri}"), None))?;
    Ok(GetSkillResult::new(to_mcp_skill(skill)))
}

pub fn read_skill_file(service: &SkillService, uri: &str) -> Option<ReadResourceResponse> {
    let entry = service.read_file(uri)?;
    Some(ReadResourceResponse::Complete(ReadResourceResult::new(
        vec![ResourceContents::text(entry.content, entry.uri.clone())
            .with_mime_type(entry.mime_type)],
    )))
}

pub fn read_skill_directory(
    service: &SkillService,
    uri: &str,
) -> Result<ReadResourceDirectoryResult, McpError> {
    let entries = service.read_directory(uri).ok_or_else(|| {
        McpError::invalid_params(format!("unknown skill directory URI: {uri}"), None)
    })?;
    let resources = entries.iter().map(file_entry_to_resource).collect();
    Ok(ListResourcesResult::with_all_items(resources))
}

pub fn skill_resources(service: &SkillService) -> Vec<Resource> {
    let mut out = Vec::new();
    for skill in service.list() {
        let dir = Resource::new(skill.dir_uri.clone(), format!("{}/", skill.name))
            .with_description(skill.description.clone())
            .with_mime_type(DIRECTORY_MIME_TYPE);
        out.push(dir);
        for file in &skill.files {
            out.push(file_entry_to_resource(file));
        }
    }
    out
}

fn file_entry_to_resource(entry: &SkillFileEntry) -> Resource {
    Resource::new(entry.uri.clone(), entry.name.clone())
        .with_mime_type(entry.mime_type)
        .with_size(entry.size)
}
