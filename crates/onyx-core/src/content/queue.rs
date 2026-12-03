use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;
use ulid::Ulid;

use crate::TaskRegistry;
use crate::content::{
    ContentKind, ContentService, DataPackScope, ModUpdateApplyInput, PackUpdateApplyInput,
    ReleaseChannel,
};
use crate::error::{CoreError, CoreResult};
use crate::launch::TaskState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ContentInstallTarget {
    Latest {
        #[serde(rename = "projectId")]
        project_id: String,
        #[serde(rename = "preferredChannel", default)]
        preferred_channel: Option<ReleaseChannel>,
        #[serde(rename = "contentKind", default)]
        content_kind: ContentKind,
        #[serde(rename = "optionalVersionIds", default)]
        optional_version_ids: Vec<String>,
    },
    ExactVersion {
        #[serde(rename = "versionId")]
        version_id: String,
        #[serde(rename = "projectId", default)]
        project_id: Option<String>,
        #[serde(rename = "contentKind", default)]
        content_kind: ContentKind,
        #[serde(rename = "optionalVersionIds", default)]
        optional_version_ids: Vec<String>,
    },
    SwitchVersion {
        #[serde(rename = "contentId")]
        content_id: String,
        #[serde(rename = "versionId")]
        version_id: String,
        #[serde(rename = "projectId", default)]
        project_id: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContentQueueStatus {
    Queued,
    Resolving,
    Downloading,
    Installed,
    Failed,
    Cancelled,
}

impl ContentQueueStatus {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Resolving | Self::Downloading)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContentQueueItem {
    pub task_id: String,
    pub instance_id: String,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub title: String,
    pub status: ContentQueueStatus,
    #[specta(type = f64)]
    pub current: u64,
    #[specta(type = f64)]
    pub total: u64,
    pub dependencies_count: u32,
    pub error: Option<String>,
    pub updated_at_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContentQueueUpdatedEvent {
    pub items: Vec<ContentQueueItem>,
}

pub trait ContentQueueObserver: Send + Sync {
    fn on_queue_updated(&self, event: ContentQueueUpdatedEvent);
}

#[derive(Clone)]
pub struct ContentInstallQueue {
    items: Arc<Mutex<HashMap<String, ContentQueueItem>>>,
    order: Arc<Mutex<Vec<String>>>,
}

impl Default for ContentInstallQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl ContentInstallQueue {
    pub fn new() -> Self {
        Self {
            items: Arc::new(Mutex::new(HashMap::new())),
            order: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Enqueues a mod installation in the background and returns immediately.
    /// Deduplicates if an active item for the same `(instance_id, project_id / version_id)` already exists.
    pub fn enqueue(
        &self,
        content: ContentService,
        tasks: TaskRegistry,
        instance_id: String,
        title: String,
        target: ContentInstallTarget,
        observer: Option<Arc<dyn ContentQueueObserver>>,
    ) -> CoreResult<ContentQueueItem> {
        let (project_id, version_id) = match &target {
            ContentInstallTarget::Latest {
                project_id,
                ..
            } => (Some(project_id.clone()), None),
            ContentInstallTarget::ExactVersion {
                version_id,
                project_id,
                ..
            } => (project_id.clone(), Some(version_id.clone())),
            ContentInstallTarget::SwitchVersion {
                version_id,
                project_id,
                ..
            } => (project_id.clone(), Some(version_id.clone())),
        };

        if matches!(target, ContentInstallTarget::SwitchVersion { .. }) {
            content.ensure_instance_not_running(&instance_id, "switch mod version")?;
        }

        // Deduplicate active queue items for the same mod on the same instance.
        {
            let guard = self
                .items
                .lock()
                .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
            if let Some(existing) = guard.values().find(|item| {
                item.instance_id == instance_id
                    && item.status.is_active()
                    && ((project_id.is_some() && item.project_id == project_id)
                        || (version_id.is_some() && item.version_id == version_id))
            }) {
                return Ok(existing.clone());
            }
        }

        let task_id = format!("modq_{}", Ulid::new());
        let item = ContentQueueItem {
            task_id: task_id.clone(),
            instance_id: instance_id.clone(),
            project_id,
            version_id,
            title,
            status: ContentQueueStatus::Queued,
            current: 0,
            total: 100,
            dependencies_count: 0,
            error: None,
            updated_at_utc: Utc::now().to_rfc3339(),
        };

        {
            let mut items = self
                .items
                .lock()
                .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
            let mut order = self
                .order
                .lock()
                .map_err(|_| CoreError::storage("content queue order poisoned"))?;
            items.insert(task_id.clone(), item.clone());
            order.push(task_id.clone());
        }
        self.notify(&observer);

        let queue = self.clone();
        let cancel = tasks.register(&task_id);
        let tid = task_id.clone();

        let fut = async move {
            queue.update_item(&tid, &observer, |it| {
                it.status = ContentQueueStatus::Resolving;
                it.updated_at_utc = Utc::now().to_rfc3339();
            });

            let q_prog = queue.clone();
            let tid_prog = tid.clone();
            let obs_prog = observer.clone();
            let progress_cb = move |evt: crate::launch::TaskProgressEvent| {
                q_prog.update_item(&tid_prog, &obs_prog, |it| {
                    it.current = evt.current;
                    it.total = evt.total.max(1);
                    if evt.step == "download" {
                        it.status = ContentQueueStatus::Downloading;
                    } else if evt.step == "dependencies" {
                        it.status = ContentQueueStatus::Resolving;
                    } else if evt.state == TaskState::Succeeded {
                        it.status = ContentQueueStatus::Installed;
                    }
                    it.updated_at_utc = Utc::now().to_rfc3339();
                });
            };

            let (mut res, optional_version_ids, optional_kind) = match target {
                ContentInstallTarget::Latest {
                    project_id,
                    preferred_channel,
                    content_kind,
                    optional_version_ids,
                } => {
                    let r = content
                        .install_latest_for_kind(
                            &instance_id,
                            &project_id,
                            content_kind,
                            preferred_channel,
                            &tid,
                            progress_cb.clone(),
                            &cancel,
                        )
                        .await;
                    (r, optional_version_ids, content_kind)
                }
                ContentInstallTarget::ExactVersion {
                    version_id,
                    content_kind,
                    optional_version_ids,
                    ..
                } => {
                    let r = content
                        .install_version_for_kind(
                            &instance_id,
                            &version_id,
                            content_kind,
                            &tid,
                            progress_cb.clone(),
                            &cancel,
                        )
                        .await;
                    (r, optional_version_ids, content_kind)
                }
                ContentInstallTarget::SwitchVersion {
                    content_id,
                    version_id,
                    ..
                } => {
                    let r = content
                        .switch_mod_version(
                            &instance_id,
                            &content_id,
                            &version_id,
                            &tid,
                            progress_cb.clone(),
                            &cancel,
                        )
                        .await;
                    (r, Vec::new(), ContentKind::Mod)
                }
            };

            if let Ok(ref mut installed) = res
                && !optional_version_ids.is_empty()
            {
                for opt_vid in optional_version_ids {
                    let trimmed = opt_vid.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if cancel.is_cancelled() {
                        res = Err(CoreError::Cancelled);
                        break;
                    }
                    match content
                        .install_version_for_kind(
                            &instance_id,
                            trimmed,
                            optional_kind,
                            &tid,
                            progress_cb.clone(),
                            &cancel,
                        )
                        .await
                    {
                        Ok(opt_res) => {
                            installed.dependencies.push(opt_res.primary);
                            installed.dependencies.extend(opt_res.dependencies);
                        }
                        Err(CoreError::Cancelled) => {
                            res = Err(CoreError::Cancelled);
                            break;
                        }
                        Err(err) => {
                            res = Err(err);
                            break;
                        }
                    }
                }
            }

            tasks.finish(&tid);

            match res {
                Ok(installed) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Installed;
                        it.project_id = installed.primary.project_id.clone().or(it.project_id.clone());
                        it.version_id = installed.primary.version_id.clone().or(it.version_id.clone());
                        it.dependencies_count = installed.dependencies.len() as u32;
                        it.current = it.total.max(1);
                        it.error = None;
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
                Err(CoreError::Cancelled) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Cancelled;
                        it.error = None;
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
                Err(err) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Failed;
                        it.error = Some(err.to_string());
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
            }
        };

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(fut);
        } else {
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(fut);
                }
            });
        }

        Ok(item)
    }

    /// Enqueues 1 or more mod updates (or version switches) into the background queue,
    /// rejecting immediately with `CoreError::Conflict` if the instance is running.
    pub fn enqueue_mod_updates(
        &self,
        content: ContentService,
        tasks: TaskRegistry,
        instance_id: String,
        updates: Vec<ModUpdateApplyInput>,
        observer: Option<Arc<dyn ContentQueueObserver>>,
    ) -> CoreResult<Vec<ContentQueueItem>> {
        let _ = content.instances.get(&instance_id)?;
        content.ensure_instance_not_running(&instance_id, "apply mod updates")?;
        let mut enqueued = Vec::with_capacity(updates.len());
        for upd in updates {
            let item = self.enqueue(
                content.clone(),
                tasks.clone(),
                instance_id.clone(),
                upd.title,
                ContentInstallTarget::ExactVersion {
                    version_id: upd.target_version_id,
                    project_id: Some(upd.project_id),
                    content_kind: ContentKind::Mod,
                    optional_version_ids: Vec::new(),
                },
                observer.clone(),
            )?;
            enqueued.push(item);
        }
        Ok(enqueued)
    }

    /// Enqueues 1 or more resource pack / shader pack updates in the background queue,
    /// preserving `.disabled` state and migrating `<shader>.txt` settings automatically.
    pub fn enqueue_pack_updates(
        &self,
        content: ContentService,
        tasks: TaskRegistry,
        instance_id: String,
        kind: ContentKind,
        updates: Vec<PackUpdateApplyInput>,
        observer: Option<Arc<dyn ContentQueueObserver>>,
    ) -> CoreResult<Vec<ContentQueueItem>> {
        if !matches!(kind, ContentKind::Resourcepack | ContentKind::Shader) {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "enqueue_pack_updates only supports resourcepack or shader",
            ));
        }
        let _ = content.instances.get(&instance_id)?;
        content.ensure_instance_not_running(&instance_id, "apply pack updates")?;

        let mut enqueued = Vec::with_capacity(updates.len());
        for upd in updates {
            let task_id = format!("pkq_{}", Ulid::new());
            let item = ContentQueueItem {
                task_id: task_id.clone(),
                instance_id: instance_id.clone(),
                project_id: Some(upd.project_id.clone()),
                version_id: Some(upd.target_version_id.clone()),
                title: upd.title.clone(),
                status: ContentQueueStatus::Queued,
                current: 0,
                total: 100,
                dependencies_count: 0,
                error: None,
                updated_at_utc: Utc::now().to_rfc3339(),
            };

            {
                let mut items = self
                    .items
                    .lock()
                    .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
                let mut order = self
                    .order
                    .lock()
                    .map_err(|_| CoreError::storage("content queue order poisoned"))?;
                items.insert(task_id.clone(), item.clone());
                order.push(task_id.clone());
            }
            self.notify(&observer);

            let queue = self.clone();
            let cancel = tasks.register(&task_id);
            let tid = task_id.clone();
            let svc = content.clone();
            let iid = instance_id.clone();
            let obs = observer.clone();
            let tasks_c = tasks.clone();

            let fut = async move {
                queue.update_item(&tid, &obs, |it| {
                    it.status = ContentQueueStatus::Resolving;
                    it.updated_at_utc = Utc::now().to_rfc3339();
                });

                let q_prog = queue.clone();
                let tid_prog = tid.clone();
                let obs_prog = obs.clone();
                let progress_cb = move |evt: crate::launch::TaskProgressEvent| {
                    q_prog.update_item(&tid_prog, &obs_prog, |it| {
                        it.current = evt.current;
                        it.total = evt.total.max(1);
                        if evt.step == "download" {
                            it.status = ContentQueueStatus::Downloading;
                        } else if evt.step == "dependencies" {
                            it.status = ContentQueueStatus::Resolving;
                        } else if evt.state == TaskState::Succeeded {
                            it.status = ContentQueueStatus::Installed;
                        }
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                };

                let res = svc
                    .switch_pack_version(
                        &iid,
                        kind,
                        &upd.file_name,
                        &upd.target_version_id,
                        &tid,
                        progress_cb,
                        &cancel,
                    )
                    .await;

                tasks_c.finish(&tid);

                match res {
                    Ok(switched) => {
                        queue.update_item(&tid, &obs, |it| {
                            it.status = ContentQueueStatus::Installed;
                            it.project_id = switched
                                .pack_item
                                .project_id
                                .clone()
                                .or(it.project_id.clone());
                            it.version_id = switched
                                .pack_item
                                .version_id
                                .clone()
                                .or(it.version_id.clone());
                            it.current = it.total.max(1);
                            it.error = None;
                            it.updated_at_utc = Utc::now().to_rfc3339();
                        });
                    }
                    Err(CoreError::Cancelled) => {
                        queue.update_item(&tid, &obs, |it| {
                            it.status = ContentQueueStatus::Cancelled;
                            it.error = None;
                            it.updated_at_utc = Utc::now().to_rfc3339();
                        });
                    }
                    Err(err) => {
                        queue.update_item(&tid, &obs, |it| {
                            it.status = ContentQueueStatus::Failed;
                            it.error = Some(err.to_string());
                            it.updated_at_utc = Utc::now().to_rfc3339();
                        });
                    }
                }
            };

            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(fut);
            } else {
                std::thread::spawn(move || {
                    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        rt.block_on(fut);
                    }
                });
            }

            enqueued.push(item);
        }
        Ok(enqueued)
    }

    /// Enqueues a Modrinth Data Pack installation (latest or exact version) into a world or global scope
    /// in the background queue and returns immediately.
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_datapack(
        &self,
        content: ContentService,
        tasks: TaskRegistry,
        instance_id: String,
        scope: DataPackScope,
        title: String,
        project_id: Option<String>,
        version_id: Option<String>,
        preferred_channel: Option<ReleaseChannel>,
        observer: Option<Arc<dyn ContentQueueObserver>>,
    ) -> CoreResult<ContentQueueItem> {
        let _ = content.resolve_datapack_dir(&instance_id, &scope)?;
        if project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
            && version_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        {
            return Err(CoreError::validation(
                Some("projectId".to_string()),
                "either projectId or versionId must be provided",
            ));
        }

        let task_id = format!("dpq_{}", Ulid::new());
        let item = ContentQueueItem {
            task_id: task_id.clone(),
            instance_id: instance_id.clone(),
            project_id: project_id.clone(),
            version_id: version_id.clone(),
            title,
            status: ContentQueueStatus::Queued,
            current: 0,
            total: 100,
            dependencies_count: 0,
            error: None,
            updated_at_utc: Utc::now().to_rfc3339(),
        };

        {
            let mut items = self
                .items
                .lock()
                .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
            let mut order = self
                .order
                .lock()
                .map_err(|_| CoreError::storage("content queue order poisoned"))?;
            items.insert(task_id.clone(), item.clone());
            order.push(task_id.clone());
        }
        self.notify(&observer);

        let queue = self.clone();
        let cancel = tasks.register(&task_id);
        let tid = task_id.clone();

        let fut = async move {
            queue.update_item(&tid, &observer, |it| {
                it.status = ContentQueueStatus::Resolving;
                it.updated_at_utc = Utc::now().to_rfc3339();
            });

            let q_prog = queue.clone();
            let tid_prog = tid.clone();
            let obs_prog = observer.clone();
            let progress_cb = move |evt: crate::launch::TaskProgressEvent| {
                q_prog.update_item(&tid_prog, &obs_prog, |it| {
                    it.current = evt.current;
                    it.total = evt.total.max(1);
                    if evt.step == "download" {
                        it.status = ContentQueueStatus::Downloading;
                    } else if evt.step == "dependencies" {
                        it.status = ContentQueueStatus::Resolving;
                    } else if evt.state == TaskState::Succeeded {
                        it.status = ContentQueueStatus::Installed;
                    }
                    it.updated_at_utc = Utc::now().to_rfc3339();
                });
            };

            let res = if let Some(vid) = version_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                content
                    .install_datapack_version(&instance_id, &scope, vid, &tid, progress_cb, &cancel)
                    .await
            } else {
                let pid = project_id.as_deref().unwrap_or_default().trim();
                content
                    .install_latest_datapack(
                        &instance_id,
                        &scope,
                        pid,
                        preferred_channel,
                        &tid,
                        progress_cb,
                        &cancel,
                    )
                    .await
            };

            tasks.finish(&tid);

            match res {
                Ok(installed) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Installed;
                        it.project_id = installed.project_id.clone().or(it.project_id.clone());
                        it.version_id = installed.version_id.clone().or(it.version_id.clone());
                        it.current = it.total.max(1);
                        it.error = None;
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
                Err(CoreError::Cancelled) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Cancelled;
                        it.error = None;
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
                Err(err) => {
                    queue.update_item(&tid, &observer, |it| {
                        it.status = ContentQueueStatus::Failed;
                        it.error = Some(err.to_string());
                        it.updated_at_utc = Utc::now().to_rfc3339();
                    });
                }
            }
        };

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(fut);
        } else {
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(fut);
                }
            });
        }

        Ok(item)
    }

    pub fn list(&self, instance_id: Option<&str>) -> CoreResult<Vec<ContentQueueItem>> {
        let items = self
            .items
            .lock()
            .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
        let order = self
            .order
            .lock()
            .map_err(|_| CoreError::storage("content queue order poisoned"))?;
        Ok(order
            .iter()
            .filter_map(|id| items.get(id))
            .filter(|it| instance_id.map(|iid| it.instance_id == iid).unwrap_or(true))
            .cloned()
            .collect())
    }

    pub fn clear_finished(
        &self,
        instance_id: Option<&str>,
        observer: Option<Arc<dyn ContentQueueObserver>>,
    ) -> CoreResult<()> {
        {
            let mut items = self
                .items
                .lock()
                .map_err(|_| CoreError::storage("content queue mutex poisoned"))?;
            let mut order = self
                .order
                .lock()
                .map_err(|_| CoreError::storage("content queue order poisoned"))?;
            items.retain(|_, it| {
                let matches_inst = instance_id.map(|iid| it.instance_id == iid).unwrap_or(true);
                !(matches_inst && !it.status.is_active())
            });
            order.retain(|id| items.contains_key(id));
        }
        self.notify(&observer);
        Ok(())
    }

    fn update_item<F>(
        &self,
        task_id: &str,
        observer: &Option<Arc<dyn ContentQueueObserver>>,
        mutate: F,
    ) where
        F: FnOnce(&mut ContentQueueItem),
    {
        if let Ok(mut guard) = self.items.lock()
            && let Some(item) = guard.get_mut(task_id)
        {
            mutate(item);
        }
        self.notify(observer);
    }

    fn notify(&self, observer: &Option<Arc<dyn ContentQueueObserver>>) {
        if let Some(obs) = observer
            && let Ok(items) = self.list(None)
        {
            obs.on_queue_updated(ContentQueueUpdatedEvent { items });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OnyxCore;
    use crate::instance::{CreateInstanceInput, InstanceRunState};
    use crate::meta::LoaderKind;
    use crate::storage::DataPaths;
    use tempfile::TempDir;

    #[tokio::test]
    async fn enqueue_allows_mod_and_datapack_downloads_while_instance_running() {
        let tmp = TempDir::new().expect("tempdir");
        let core = OnyxCore::from_paths(
            DataPaths::from_root(tmp.path().to_path_buf()).expect("paths"),
        )
        .expect("core init");
        let inst = core
            .instances
            .create(CreateInstanceInput {
                name: "RunningDownloadTest".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Fabric,
                loader_version: Some("0.16.10".to_string()),
                icon_key: None,
                group_id: None,
                notes: None,
            })
            .expect("create instance");

        core.instances
            .set_run_state(&inst.id, InstanceRunState::Running);

        // New mod download should enqueue without Conflict
        let mod_item = core
            .content_queue
            .enqueue(
                core.content.clone(),
                core.tasks.clone(),
                inst.id.clone(),
                "Sodium".to_string(),
                ContentInstallTarget::Latest {
                    project_id: "AANobbMI".to_string(),
                    preferred_channel: None,
                    content_kind: ContentKind::Mod,
                    optional_version_ids: Vec::new(),
                },
                None,
            )
            .expect("enqueue mod while running");
        let _ = core.tasks.cancel(&mod_item.task_id);

        // New datapack download should enqueue without Conflict
        let dp_item = core
            .content_queue
            .enqueue_datapack(
                core.content.clone(),
                core.tasks.clone(),
                inst.id.clone(),
                DataPackScope::Global,
                "Terralith".to_string(),
                Some("8oi3bsk5".to_string()),
                None,
                None,
                None,
            )
            .expect("enqueue datapack while running");
        let _ = core.tasks.cancel(&dp_item.task_id);

        // Destructive version switch must still be rejected while running
        let switch_err = core
            .content_queue
            .enqueue(
                core.content.clone(),
                core.tasks.clone(),
                inst.id.clone(),
                "Sodium".to_string(),
                ContentInstallTarget::SwitchVersion {
                    content_id: "existing-id".to_string(),
                    version_id: "ver-1".to_string(),
                    project_id: Some("AANobbMI".to_string()),
                },
                None,
            )
            .expect_err("switch version must still conflict while running");
        assert!(matches!(switch_err, CoreError::Conflict { .. }));
    }
}
