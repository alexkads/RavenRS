//! The plugins that come compiled in. Each one is made switched off and does nothing until the
//! core starts it; the administrator switches any of them off with `rpw plugins desligar`.

use std::sync::Arc;

use rpw_plugin_agent_local::AgentLocalPlugin;
use rpw_plugin_agent_remote::AgentRemotePlugin;
use rpw_plugin_api::CiPlugin;
use rpw_plugin_api_trigger::ApiTriggerPlugin;
use rpw_plugin_artifacts::ArtifactsPlugin;
use rpw_plugin_azure_devops::AzureDevopsPlugin;
use rpw_plugin_cargo::CargoPlugin;
use rpw_plugin_credentials::CredentialsPlugin;
use rpw_plugin_cron::CronPlugin;
use rpw_plugin_docker::DockerPlugin;
use rpw_plugin_email::EmailPlugin;
use rpw_plugin_explain::ExplainPlugin;
use rpw_plugin_fleet::FleetPlugin;
use rpw_plugin_format_azure_pipelines::AzurePipelinesPlugin;
use rpw_plugin_format_jenkinsfile::JenkinsfilePlugin;
use rpw_plugin_format_toml::TomlFormatPlugin;
use rpw_plugin_git::GitPlugin;
use rpw_plugin_github::GithubPlugin;
use rpw_plugin_junit::JunitPlugin;
use rpw_plugin_kubernetes::KubernetesPlugin;
use rpw_plugin_lock::LockPlugin;
use rpw_plugin_metrics::MetricsPlugin;
use rpw_plugin_shell::ShellPlugin;
use rpw_plugin_webhook_github::WebhookGithubPlugin;
use rpw_plugin_webhook_out::WebhookOutPlugin;
use rpw_plugin_workspace::WorkspacePlugin;

/// Every plugin compiled in, in the order they are listed.
pub fn builtin() -> Vec<Arc<dyn CiPlugin>> {
    vec![
        Arc::new(TomlFormatPlugin),
        Arc::new(JenkinsfilePlugin),
        Arc::new(AzurePipelinesPlugin::new()),
        Arc::new(ShellPlugin::new()),
        Arc::new(GitPlugin::new()),
        Arc::new(LockPlugin::new()),
        Arc::new(WorkspacePlugin::new()),
        Arc::new(ApiTriggerPlugin::new()),
        Arc::new(CronPlugin::new()),
        Arc::new(WebhookGithubPlugin::new()),
        Arc::new(CredentialsPlugin),
        Arc::new(GithubPlugin::new()),
        Arc::new(DockerPlugin::new()),
        Arc::new(KubernetesPlugin::new()),
        Arc::new(AzureDevopsPlugin::new()),
        Arc::new(ArtifactsPlugin::new()),
        Arc::new(JunitPlugin::new()),
        Arc::new(CargoPlugin::new()),
        Arc::new(EmailPlugin::new()),
        Arc::new(WebhookOutPlugin::new()),
        Arc::new(MetricsPlugin::new()),
        Arc::new(ExplainPlugin::new()),
        Arc::new(AgentLocalPlugin::new()),
        Arc::new(AgentRemotePlugin::new()),
        Arc::new(FleetPlugin::new()),
    ]
}
