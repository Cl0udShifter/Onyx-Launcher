import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUpCircle, Plus, Search } from "lucide-react";
import { api, type CrashReportSummary } from "./lib/api";
import type {
  Account_Serialize,
  ContentQueueItem_Serialize,
  DownloadedUpdate,
  GlobalSettings_Serialize,
  InstanceGroup,
  InstanceSummary_Serialize,
  LaunchMode,
  LogEntry_Serialize,
  TaskProgressEvent_Serialize,
  UpdateCheckResult_Serialize,
} from "./lib/bindings";
import { normalizeCoreError, type ParsedCoreError, type RecoveryAction } from "./lib/errors";
import { createTaskId } from "./lib/format";
import { OnyxPixelWordmark } from "./components/BrandIcons";
import { CommandPalette } from "./components/CommandPalette";
import { CreateInstanceModal } from "./components/CreateInstanceModal";
import { InstanceDrawer } from "./components/InstanceDrawer";
import { KineticDock, type AppRoute } from "./components/KineticDock";
import { ToastHost, type ToastItem } from "./components/ToastHost";
import { UpdateModal } from "./components/UpdateModal";
import { ConsoleScreen } from "./screens/ConsoleScreen";
import { JavaScreen } from "./screens/JavaScreen";
import { LibraryScreen } from "./screens/LibraryScreen";
import { ModrinthScreen } from "./screens/ModrinthScreen";
import { SettingsScreen, type SettingsTab } from "./screens/SettingsScreen";

const ROUTE_TITLES: Record<AppRoute, { title: string; subtitle: string }> = {
  library: { title: "Biblioteca", subtitle: "Instancias e lancamento rapido" },
  modrinth: { title: "Modrinth", subtitle: "Buscar e instalar mods verificados" },
  console: { title: "Console", subtitle: "Logs em tempo real e diagnostico" },
  java: { title: "Java Runtimes", subtitle: "Deteccao local e instalacao Temurin" },
  settings: { title: "Configuracoes", subtitle: "Preferencias globais, rede e contas" },
};

export function App() {
  const [route, setRoute] = useState<AppRoute>("library");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [instances, setInstances] = useState<InstanceSummary_Serialize[]>([]);
  const [groups, setGroups] = useState<InstanceGroup[]>([]);
  const [accounts, setAccounts] = useState<Account_Serialize[]>([]);
  const [settings, setSettings] = useState<GlobalSettings_Serialize | null>(null);
  const [loading, setLoading] = useState(true);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [createOpen, setCreateOpen] = useState(false);
  const [inspectedId, setInspectedId] = useState<string | null>(null);
  const [consoleInstanceId, setConsoleInstanceId] = useState<string | null>(null);
  const [modrinthInstanceId, setModrinthInstanceId] = useState<string | null>(null);
  const [requestedJavaMajor, setRequestedJavaMajor] = useState<number | null>(null);
  const [progressByInstance, setProgressByInstance] = useState<
    Record<string, TaskProgressEvent_Serialize | undefined>
  >({});
  const [logsByInstance, setLogsByInstance] = useState<
    Record<string, LogEntry_Serialize[]>
  >({});
  const [crashByInstance, setCrashByInstance] = useState<
    Record<string, CrashReportSummary | null | undefined>
  >({});
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [appVersion, setAppVersion] = useState("0.1.0");
  const [updateCheck, setUpdateCheck] = useState<UpdateCheckResult_Serialize | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [downloadedUpdate, setDownloadedUpdate] = useState<DownloadedUpdate | null>(null);
  const [downloadingUpdate, setDownloadingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [updateError, setUpdateError] = useState<ParsedCoreError | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [contentQueue, setContentQueue] = useState<ContentQueueItem_Serialize[]>([]);
  const launchTasksRef = useRef<Record<string, string>>({});
  const updateTaskIdRef = useRef<string | null>(null);

  const pushToast = useCallback(
    (
      tone: ToastItem["tone"],
      title: string,
      message?: string,
      recovery?: RecoveryAction,
    ) => {
      const id = createTaskId("toast");
      setToasts((prev) => [...prev.slice(-3), { id, tone, title, message, recovery }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 5200);
    },
    [],
  );

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const refreshInstancesAndGroups = useCallback(async () => {
    const [instList, grpList] = await Promise.all([api.instanceList(), api.groupList()]);
    setInstances(instList);
    setGroups(grpList);
  }, []);

  const refreshAccounts = useCallback(async () => {
    const list = await api.authListAccounts();
    setAccounts(list);
  }, []);

  useEffect(() => {
    let active = true;
    setLoading(true);
    Promise.all([
      api.getAppInfo(),
      api.instanceList(),
      api.groupList(),
      api.authListAccounts(),
      api.settingsGet(),
    ])
      .then(([appInfo, instList, grpList, accList, globalSettings]) => {
        if (!active) return;
        setAppVersion(appInfo.coreVersion);
        setInstances(instList);
        setGroups(grpList);
        setAccounts(accList);
        setSettings(globalSettings);
        if (instList[0]) {
          setConsoleInstanceId(instList[0].id);
        }
        // Background update check when autoCheck is enabled and interval elapsed
        if (globalSettings.updates.autoCheck) {
          const lastCheckedMs = globalSettings.updates.lastCheckedAtUtc
            ? Date.parse(globalSettings.updates.lastCheckedAtUtc)
            : 0;
          const intervalMs = Math.max(1, globalSettings.updates.checkIntervalHours) * 3_600_000;
          if (!lastCheckedMs || Date.now() - lastCheckedMs >= intervalMs) {
            api
              .updaterCheck(null)
              .then((res) => {
                if (active) setUpdateCheck(res);
              })
              .catch(() => {
                // Silent failure on automatic background check
              });
          }
        }
        // Preload recent logs for crashed or running instances
        instList
          .filter((i) => i.runState === "running" || i.runState === "crashed")
          .forEach((i) => {
            api.launchGetRecentLogs(i.id, 300).then((logs) => {
              if (active && logs.length > 0) {
                setLogsByInstance((prev) => ({ ...prev, [i.id]: logs }));
              }
            });
          });
      })
      .catch((err) => {
        if (!active) return;
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message, parsed.recovery);
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
    };
  }, [pushToast]);

  // Listen for Core instance:state-changed events
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    api
      .listenInstanceStateChanged((ev) => {
        setInstances((prev) =>
          prev.map((item) =>
            item.id === ev.instanceId ? { ...item, runState: ev.state } : item,
          ),
        );
        if (ev.crash) {
          setCrashByInstance((prev) => ({ ...prev, [ev.instanceId]: ev.crash }));
        }
        if (ev.state === "crashed" && settings?.console.showOnError) {
          setConsoleInstanceId(ev.instanceId);
          setRoute("console");
        }
        if (ev.state === "idle" || ev.state === "crashed") {
          setProgressByInstance((prev) => ({ ...prev, [ev.instanceId]: undefined }));
          delete launchTasksRef.current[ev.instanceId];
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [settings?.console.showOnError]);

  // Listen for Core content:queue-updated events and load initial queue
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    api
      .contentListInstallQueue(null)
      .then((items) => {
        if (active) setContentQueue(items);
      })
      .catch(() => {
        // Ignore initial queue read error
      });

    api
      .listenContentQueueUpdated((ev) => {
        if (active) setContentQueue(ev.items);
      })
      .then((fn) => {
        unlisten = fn;
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  // Global Ctrl+K shortcut
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCmdOpen((v) => !v);
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const activeAccount = useMemo(
    () => accounts.find((a) => a.active) ?? accounts[0] ?? null,
    [accounts],
  );

  const runningCount = useMemo(
    () => instances.filter((i) => i.runState === "running").length,
    [instances],
  );

  const inspectedInstance = useMemo(
    () => instances.find((i) => i.id === inspectedId) ?? null,
    [instances, inspectedId],
  );

  const handleLaunch = useCallback(
    async (
      instanceId: string,
      mode: LaunchMode = "normal",
      quickPlayServer?: string,
      quickPlayWorld?: string,
    ) => {
      const taskId = createTaskId("launch");
      launchTasksRef.current[instanceId] = taskId;
      setCrashByInstance((prev) => ({ ...prev, [instanceId]: null }));
      setConsoleInstanceId(instanceId);

      if (settings?.console.showOnLaunch) {
        setRoute("console");
      }

      const maxLines = settings?.console.maxLines ?? 5000;
      try {
        await api.launchInstance(
          {
            instanceId,
            accountId: activeAccount?.id ?? null,
            mode,
            quickPlayServer: quickPlayServer ?? null,
            quickPlayWorld: quickPlayWorld ?? null,
          },
          taskId,
          (ev) => {
            setProgressByInstance((prev) => ({ ...prev, [instanceId]: ev }));
          },
          (batch) => {
            setLogsByInstance((prev) => {
              const merged = [...(prev[instanceId] ?? []), ...batch];
              return {
                ...prev,
                [instanceId]: merged.length > maxLines ? merged.slice(-maxLines) : merged,
              };
            });
          },
        );
      } catch (err) {
        const parsed = normalizeCoreError(err);
        if (parsed.code !== "CANCELLED") {
          pushToast("error", parsed.title, parsed.message, parsed.recovery);
        } else {
          pushToast("info", "Lancamento cancelado");
        }
        setProgressByInstance((prev) => ({ ...prev, [instanceId]: undefined }));
      }
    },
    [activeAccount?.id, pushToast, settings?.console.maxLines, settings?.console.showOnLaunch],
  );

  const handleStop = useCallback(
    async (instanceId: string) => {
      try {
        await api.launchKillInstance(instanceId);
        pushToast("info", "Processo encerrado");
      } catch (err) {
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message, parsed.recovery);
      }
    },
    [pushToast],
  );

  const handleCancelLaunch = useCallback(async (instanceId: string) => {
    const taskId = launchTasksRef.current[instanceId];
    if (taskId) await api.taskCancel(taskId);
  }, []);

  const handleOpenFolder = useCallback(
    async (instanceId: string) => {
      try {
        await api.instanceOpenFolder(instanceId);
      } catch (err) {
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message);
      }
    },
    [pushToast],
  );

  const handleSwitchAccount = useCallback(
    async (accountId: string) => {
      try {
        const acc = await api.authSetActiveAccount(accountId);
        await refreshAccounts();
        pushToast("success", "Conta ativa alterada", acc.username);
      } catch (err) {
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message);
      }
    },
    [pushToast, refreshAccounts],
  );

  const handleRecovery = useCallback((action: RecoveryAction) => {
    if (action.type === "install_java") {
      setRequestedJavaMajor(action.major);
      setRoute("java");
    } else if (action.type === "open_java") {
      setRoute("java");
    } else if (action.type === "open_accounts") {
      setSettingsTab("accounts");
      setRoute("settings");
    }
  }, []);

  const handleToggleGroupCollapse = useCallback(async (group: InstanceGroup) => {
    const updated = { ...group, collapsed: !group.collapsed };
    setGroups((prev) => prev.map((g) => (g.id === group.id ? updated : g)));
    try {
      await api.groupUpsert(updated);
    } catch {
      // Revert on failure
      setGroups((prev) => prev.map((g) => (g.id === group.id ? group : g)));
    }
  }, []);

  const handleCreateGroup = useCallback(
    async (name: string) => {
      const next: InstanceGroup = {
        id: createTaskId("grp"),
        name,
        collapsed: false,
        order: groups.length,
      };
      try {
        await api.groupUpsert(next);
        setGroups((prev) => [...prev, next]);
        pushToast("success", "Grupo criado", name);
      } catch (err) {
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message);
      }
    },
    [groups.length, pushToast],
  );

  const handleCheckUpdates = useCallback(
    async (includePrerelease: boolean | null = null) => {
      setCheckingUpdate(true);
      setUpdateError(null);
      try {
        const res = await api.updaterCheck(includePrerelease);
        setUpdateCheck(res);
        if (res.updateAvailable && res.release) {
          pushToast("info", `Atualizacao v${res.release.version} disponivel`);
        } else {
          pushToast("success", "Onyx Launcher atualizado", `Versao atual: v${res.currentVersion}`);
        }
      } catch (err) {
        const parsed = normalizeCoreError(err);
        setUpdateError(parsed);
        pushToast("error", parsed.title, parsed.message, parsed.recovery);
      } finally {
        setCheckingUpdate(false);
      }
    },
    [pushToast],
  );

  const handleDownloadUpdate = useCallback(async () => {
    const release = updateCheck?.release;
    if (!release) return;
    const taskId = createTaskId("upd");
    updateTaskIdRef.current = taskId;
    setDownloadingUpdate(true);
    setUpdateProgress(null);
    setUpdateError(null);
    try {
      const result = await api.updaterDownload(release, taskId, (ev) => {
        setUpdateProgress(ev);
      });
      setDownloadedUpdate(result);
      pushToast(
        "success",
        `Atualizacao v${result.version} baixada`,
        result.sha256Verified ? "SHA-256 verificado." : "Pronta para instalar.",
      );
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setUpdateError(parsed);
        pushToast("error", parsed.title, parsed.message);
      } else {
        pushToast("info", "Download da atualizacao cancelado");
      }
    } finally {
      setDownloadingUpdate(false);
      setUpdateProgress(null);
      updateTaskIdRef.current = null;
    }
  }, [pushToast, updateCheck?.release]);

  const handleCancelUpdateDownload = useCallback(async () => {
    if (updateTaskIdRef.current) {
      await api.taskCancel(updateTaskIdRef.current);
    }
  }, []);

  const handleInstallUpdate = useCallback(async () => {
    if (!downloadedUpdate) return;
    setInstallingUpdate(true);
    setUpdateError(null);
    try {
      await api.updaterInstall(downloadedUpdate.installerPath);
      pushToast("success", "Instalador iniciado", "O Onyx Launcher sera reiniciado.");
    } catch (err) {
      const parsed = normalizeCoreError(err);
      setUpdateError(parsed);
      pushToast("error", parsed.title, parsed.message);
    } finally {
      setInstallingUpdate(false);
    }
  }, [downloadedUpdate, pushToast]);

  const handleSkipUpdateVersion = useCallback(
    async (version: string | null) => {
      setUpdateError(null);
      try {
        const updatedSettings = await api.updaterSkipVersion(version);
        setSettings(updatedSettings);
        setUpdateCheck((prev) =>
          prev
            ? {
                ...prev,
                skipped: Boolean(version && prev.release?.version === version),
              }
            : null,
        );
        if (version) {
          setUpdateModalOpen(false);
          pushToast("info", `Versao v${version} ignorada`);
        } else {
          pushToast("info", "Aviso de atualizacao restaurado");
        }
      } catch (err) {
        const parsed = normalizeCoreError(err);
        setUpdateError(parsed);
        pushToast("error", parsed.title, parsed.message);
      }
    },
    [pushToast],
  );

  const visibleUpdateRelease =
    updateCheck?.updateAvailable && !updateCheck.skipped && updateCheck.release
      ? updateCheck.release
      : null;

  const headerInfo = ROUTE_TITLES[route];

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-onyx-canvas text-onyx-ink">
      {/* Kinetic Dock (64px) */}
      <KineticDock
        route={route}
        onNavigate={(next) => setRoute(next)}
        onOpenCommandPalette={() => setCmdOpen(true)}
        activeAccount={activeAccount}
        runningCount={runningCount}
        updateAvailable={Boolean(visibleUpdateRelease)}
        onOpenAccounts={() => {
          setSettingsTab("accounts");
          setRoute("settings");
        }}
      />

      {/* Right Main Column */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Top Utility Bar (52px) */}
        <header className="flex h-[52px] shrink-0 items-center justify-between gap-4 border-b border-onyx-border bg-onyx-canvas px-6">
          <div className="flex min-w-0 items-center gap-3">
            <OnyxPixelWordmark className="hidden text-onyx-accent sm:inline" />
            <span className="hidden h-4 w-px bg-onyx-border sm:inline-block" aria-hidden="true" />
            <h1 className="truncate text-base font-bold tracking-tight text-onyx-ink">
              {headerInfo.title}
            </h1>
            <span className="hidden text-xs text-onyx-muted md:inline">
              {route === "library"
                ? `${instances.length} ${instances.length === 1 ? "instancia" : "instancias"}`
                : headerInfo.subtitle}
            </span>
          </div>

          <div className="flex items-center gap-2.5">
            {visibleUpdateRelease ? (
              <button
                type="button"
                onClick={() => setUpdateModalOpen(true)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/50 bg-onyx-accent/14 px-2.5 text-xs font-semibold text-onyx-accent hover:bg-onyx-accent/25"
              >
                <ArrowUpCircle size={14} />
                <span className="font-mono-tech">v{visibleUpdateRelease.version}</span>
              </button>
            ) : null}

            <button
              type="button"
              onClick={() => setCmdOpen(true)}
              className="anim-btn flex h-8 cursor-pointer items-center gap-2 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            >
              <Search size={13} className="text-onyx-accent" />
              <span className="hidden sm:inline">Comandos rapidos...</span>
              <kbd className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                Ctrl+K
              </kbd>
            </button>

            <button
              type="button"
              onClick={() => setCreateOpen(true)}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Plus size={14} strokeWidth={2.2} />
              <span>Nova Instancia</span>
            </button>
          </div>
        </header>

        {/* Scrollable Screen Area */}
        <main className={`min-h-0 flex-1 ${route === "modrinth" ? "overflow-hidden" : "overflow-y-auto"}`}>
          {route === "library" ? (
            <LibraryScreen
              instances={instances}
              groups={groups}
              loading={loading}
              progressByInstance={progressByInstance}
              onLaunch={(id) => handleLaunch(id)}
              onStop={handleStop}
              onCancelLaunch={handleCancelLaunch}
              onInspect={(id) => setInspectedId(id)}
              onOpenFolder={handleOpenFolder}
              onOpenConsole={(id) => {
                setConsoleInstanceId(id);
                setRoute("console");
              }}
              onCreateInstance={() => setCreateOpen(true)}
              onToggleGroupCollapse={handleToggleGroupCollapse}
              onCreateGroup={handleCreateGroup}
            />
          ) : null}

          {route === "modrinth" ? (
            <ModrinthScreen
              instances={instances}
              initialInstanceId={modrinthInstanceId}
              queueItems={contentQueue}
              onCancelQueueItem={async (taskId) => {
                try {
                  await api.taskCancel(taskId);
                } catch (err) {
                  const parsed = normalizeCoreError(err);
                  pushToast("error", parsed.title, parsed.message);
                }
              }}
              onClearFinishedQueue={async (instanceId) => {
                try {
                  await api.contentClearFinishedQueue(instanceId);
                } catch (err) {
                  const parsed = normalizeCoreError(err);
                  pushToast("error", parsed.title, parsed.message);
                }
              }}
              onNotify={(title, msg) => pushToast("success", title, msg)}
              onCreateInstance={() => setCreateOpen(true)}
            />
          ) : null}

          {route === "console" ? (
            <ConsoleScreen
              instances={instances}
              selectedInstanceId={consoleInstanceId}
              onSelectInstance={(id) => setConsoleInstanceId(id)}
              logsByInstance={logsByInstance}
              crashByInstance={crashByInstance}
              onClearLogs={(id) => setLogsByInstance((prev) => ({ ...prev, [id]: [] }))}
              onLaunch={(id) => handleLaunch(id)}
              onStop={handleStop}
              onNotify={(title, msg) => pushToast("success", title, msg)}
            />
          ) : null}

          {route === "java" ? (
            <JavaScreen
              onNotify={(title, msg) => pushToast("success", title, msg)}
              requestedMajor={requestedJavaMajor}
              onClearRequestedMajor={() => setRequestedJavaMajor(null)}
            />
          ) : null}

          {route === "settings" ? (
            <SettingsScreen
              initialTab={settingsTab}
              settings={settings}
              accounts={accounts}
              currentVersion={appVersion}
              updateCheck={updateCheck}
              checkingUpdate={checkingUpdate}
              downloadedUpdate={downloadedUpdate}
              downloadingUpdate={downloadingUpdate}
              installingUpdate={installingUpdate}
              updateProgress={updateProgress}
              runningCount={runningCount}
              onCheckUpdates={handleCheckUpdates}
              onDownloadUpdate={handleDownloadUpdate}
              onCancelUpdateDownload={handleCancelUpdateDownload}
              onInstallUpdate={handleInstallUpdate}
              onSkipUpdateVersion={handleSkipUpdateVersion}
              onOpenUpdateModal={() => setUpdateModalOpen(true)}
              onSettingsSaved={(updated) => setSettings(updated)}
              onAccountsChanged={refreshAccounts}
              onNotify={(title, msg) => pushToast("success", title, msg)}
            />
          ) : null}
        </main>
      </div>

      {/* Overlays */}
      <InstanceDrawer
        instance={inspectedInstance}
        globalSettings={settings}
        progress={inspectedInstance ? progressByInstance[inspectedInstance.id] : undefined}
        logs={inspectedInstance ? (logsByInstance[inspectedInstance.id] ?? []) : []}
        onClose={() => setInspectedId(null)}
        onLaunch={handleLaunch}
        onStop={handleStop}
        onCancelLaunch={handleCancelLaunch}
        onOpenFolder={handleOpenFolder}
        onOpenFullConsole={(id) => {
          setConsoleInstanceId(id);
          setRoute("console");
        }}
        onOpenModrinthForInstance={(id) => {
          setModrinthInstanceId(id);
          setRoute("modrinth");
        }}
        onDeleted={(id) => {
          setInstances((prev) => prev.filter((i) => i.id !== id));
          pushToast("info", "Instancia movida para a lixeira");
        }}
        onUpdated={() => {
          refreshInstancesAndGroups();
          pushToast("success", "Instancia atualizada");
        }}
      />

      <CreateInstanceModal
        open={createOpen}
        groups={groups}
        onClose={() => setCreateOpen(false)}
        onCreated={(created) => {
          refreshInstancesAndGroups();
          pushToast("success", "Instancia criada", `${created.name} (${created.minecraftVersion})`);
        }}
      />

      <CommandPalette
        open={cmdOpen}
        onClose={() => setCmdOpen(false)}
        instances={instances}
        accounts={accounts}
        onLaunchInstance={(id) => handleLaunch(id)}
        onOpenInstanceFolder={handleOpenFolder}
        onInspectInstance={(id) => setInspectedId(id)}
        onNavigate={(next) => setRoute(next)}
        onOpenCreateInstance={() => setCreateOpen(true)}
        onSwitchAccount={handleSwitchAccount}
        updateAvailableVersion={visibleUpdateRelease?.version ?? null}
        onOpenUpdates={() => {
          if (visibleUpdateRelease) {
            setUpdateModalOpen(true);
          } else {
            setSettingsTab("updates");
            setRoute("settings");
            handleCheckUpdates(null);
          }
        }}
      />

      <UpdateModal
        open={updateModalOpen}
        updateCheck={updateCheck}
        downloaded={downloadedUpdate}
        downloading={downloadingUpdate}
        installing={installingUpdate}
        progress={updateProgress}
        runningCount={runningCount}
        error={updateError}
        onDismissError={() => setUpdateError(null)}
        onClose={() => setUpdateModalOpen(false)}
        onDownload={handleDownloadUpdate}
        onCancelDownload={handleCancelUpdateDownload}
        onInstall={handleInstallUpdate}
        onSkipVersion={(ver) => handleSkipUpdateVersion(ver)}
      />

      <ToastHost toasts={toasts} onDismiss={dismissToast} onRecover={handleRecovery} />
    </div>
  );
}
