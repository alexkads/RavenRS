//! The model of a business application, with no GUI: entities, a layered application
//! model, object spaces, actions, controllers, frames and modules.
//!
//! ```
//! use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, MemoryDatabase, ModelLayers, ModelLayer, ObjectSpace, generate_model};
//!
//! let account = EntityInfo::new("Account")
//!     .caption("Conta")
//!     .navigation("Cadastros")
//!     .field(FieldInfo::new("id", FieldKind::Integer).key())
//!     .field(FieldInfo::new("name", FieldKind::Text).caption("Nome").default_property());
//!
//! // The model: a list, a form and a place in the navigation, changed by a layer.
//! let mut layers = ModelLayers::new(generate_model(std::slice::from_ref(&account))?);
//! layers.set(&ModelLayer::User, &["NavigationItems", "Cadastros"], "Caption", "Registros".into());
//! let model = layers.merged();
//! assert_eq!(model.root.at(&["NavigationItems", "Cadastros"]).and_then(|n| n.text("Caption")), Some("Registros"));
//!
//! // The records: nothing is kept until the commit.
//! let mut space = MemoryDatabase::new(vec![account])?.space();
//! let mut object = space.new_object("Account")?;
//! object.set("name", "Corrente");
//! space.save(object)?;
//! assert!(space.is_modified());
//! space.commit()?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod action;
mod action_types;
mod appearance;
mod controller;
mod due_digest;
mod entity;
mod files;
mod frame;
mod functions;
mod job;
mod json;
#[cfg(feature = "live")]
mod live_list;
mod manifest;
mod model;
mod model_node;
mod module;
mod module_api;
mod module_plan;
mod object;
mod outbox;
mod provider;
mod record_action;
mod records;
mod security;
mod settings;
#[cfg(feature = "source")]
mod source;
mod space;
mod validation;
mod workflow;

pub use action::{
    Action, ActionCategory, ActionContext, ActionError, ActionKind, ActionResult, ChoiceItem, CriteriaMode,
    Message, Nesting, REASON_APPEARANCE, REASON_CONTROLLER, REASON_CRITERIA, REASON_RUNNING, REASON_SCOPE,
    REASON_SECURITY, REASON_SELECTION, Reasons, TargetScope,
};
pub use action_types::{ActionInput, MessageKind};
pub use appearance::Appearance;
pub use controller::{ViewController, WindowController};
pub use entity::{
    Amendment, AmendmentApply, AmendmentKind, AppearanceContext, AppearanceRule, AppearanceTarget,
    CLOSING_CURRENT, CLOSING_REOPENED, ClosingError, Comparison, DataAccess, DueDigest, EXACT_DIGITS,
    EntityInfo, EnumOption, FieldInfo, FieldKind, ListFilter, ListIndicator, ModelError, ModelNode, Object,
    Operand, PeriodClosing, RecordAction, Reminder, Rule, RuleKind, Seal, Selection, Severity, StateMachine,
    StoredList, StoredLookup, TextComparison, Tint, Transition, ViewVariant, apply_amendment, approve,
    archived_document, back_reference, check_amendment_model, check_amendments, check_closing,
    check_closing_model, check_transitions, closing_digest, closing_key, closing_versions,
    closing_versions_entity, exact_decimal, exact_decimals, local_now, local_today, missing_closing_entities,
    reopen, revised_owners,
};
pub use files::{AttachmentStore, MemoryAttachmentStore};
pub use frame::{Frame, FrameContext, FrameEvent, ViewInfo, ViewKind};
pub use functions::{environment, register_function};
pub use job::{Job, JobChange, JobContext, JobWaker, JobWork};
pub use json::{object_from_json, value_to_json};
pub use manifest::{GuardedObjectSpace, ModuleManifest, Target, Version, VersionRange};
#[cfg(not(target_arch = "wasm32"))]
pub use model::FileStore;
pub use model::{
    Diff, EmbeddedStore, MemoryModelStore, MergedModel, ModelLayer, ModelLayers, ModelStore, StoredModel,
    UnusableNode, check_model, generate_model,
};
pub use module::{Application, ApplicationBuilder};
pub use module_api::{DashboardContent, DashboardInfo, DashboardItem, Module, Notice, NoticeKind};
pub use module_plan::{ModuleEntry, ModuleHost, ModulePlan, ModuleRefusal, plan_modules};
pub use object::{BusinessObject, FieldValue, ObjectSpaceExt};
pub use outbox::{
    Dispatcher, Emitted, Event, OUTBOX_EVENT, OUTBOX_REPROCESS, OutboxModule, Report, outbox_entity,
};
pub use provider::{CAN_TELL_STATUS, EventSink, Provider};
pub use ravenrs_app_derive::{BusinessEnum, BusinessObject};
#[cfg(not(target_arch = "wasm32"))]
pub use ravenrs_core::FileStorage;
pub use ravenrs_core::{MemoryStorage, Storage};
pub use ravenrs_criteria::{Criteria, Culture, MoneyError, Remainder, Value, allocate, allocate_by};

pub use due_digest::{
    DIGEST_ADVANCE_DAYS, Digest, DigestPreference, DigestWords, digest_of, digest_preference, due_digest_for,
    set_digest_preference,
};
pub use records::{
    AppRecordsModule, DRAFT_ENTITY, Draft, SEQUENCE_ENTITY, draft_entity, drafts, next_number, save_draft,
    sequence_entity, take_draft,
};
pub use security::{
    ACCESS_EXPIRED, ADMINISTRATORS_ROLE, Access, AccessError, AuditMode, AuditSettings, AuditTrail,
    AuditedObjectSpace, AuthError, Authenticator, Claims, Credentials, ExternalSignIn, Identity,
    IdentityProvider, MIN_PASSWORD_CHARS, Operation, PasswordError, PasswordPolicy, PermissionPolicy,
    Permissions, Role, RoleMerge, SECURITY_ACTION_PERMISSION, SECURITY_API_KEY, SECURITY_AUDIT_ENTRY,
    SECURITY_EXTERNAL_LOGIN, SECURITY_MEMBER_PERMISSION, SECURITY_NAVIGATION_PERMISSION,
    SECURITY_OBJECT_PERMISSION, SECURITY_ROLE, SECURITY_TEMPORARY_ACCESS, SECURITY_TYPE_PERMISSION,
    SECURITY_USER, SECURITY_USER_ROLE, SecuredObjectSpace, SecurityContext, SpaceMaker, TemporaryAccess,
    TemporaryAccessPolicy, UserDirectory, audit_entity, hash_password, security_entities, verify_password,
};
pub use settings::{
    APP_SETTING, MemorySettings, RecordSettings, SettingScope, SettingsStore, settings_entity,
};
#[cfg(feature = "source")]
pub use source::{SourceError, entities_from_source, entities_from_spec};
pub use space::{
    Change, ChangeSet, MemoryDatabase, MemoryObjectSpace, Merged, ObjectSpace, Query, SpaceError, SpaceEvent,
    SpaceWatcher, check_query, check_version, key_of, key_text, key_value, merge_changes, next_version,
    read_version, run_query,
};
pub use validation::{CONTEXT_DELETE, CONTEXT_SAVE, RuleWords, Violation, validate, validate_in_place};
pub use workflow::reminders_of;

/// Registers this crate's types with a playground's interpreter (feature `live`).
#[cfg(feature = "live")]
pub fn live_expose(registry: &mut ravenrs_live::Registry) {
    live_list::expose_all(registry);
}
