import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUpCircle, FolderOpen, Plus, Search } from "lucide-react";
import { api, isTauriRuntime } from "./lib/api";
import type {
  Account_Serialize,
  CliAction_Serialize,
  ContentQueueItem_Serialize,
  DownloadedUpdate,
  GlobalSettings_Serialize,
  InstanceSummary_Serialize,
  LaunchMode,
  LogEntry_Serialize,
  SystemMemoryCheck_Serialize,
  TaskProgressEvent_Serialize,
  UpdateCheckResult_Serialize,
} from "./lib/bindings";
import { normalizeCoreError, type ParsedCoreError, type RecoveryAction } from "./lib/errors";
import { createTaskId, getLoaderMeta } from "./lib/format";
import { applyAppTheme } from "./lib/themes";
import {
  InstanceCrestIcon,
  OnyxPixelWordmark,
} from "./components/BrandIcons";
import { KineticDock, type AppRoute, type InstanceTab } from "./components/KineticDock";
import { LaunchButton } from "./components/LaunchButton";
import { LowMemoryConfirmModal } from "./components/LowMemoryConfirmModal";
import { ToastHost, type ToastItem } from "./components/ToastHost";
import { LibraryScreen } from "./screens/LibraryScreen";
import type { SettingsTab } from "./screens/SettingsScreen";

const CommandPalette = lazy(() =>
  import("./components/CommandPalette").then((m) => ({ default: m.CommandPalette })),
);
const CreateInstanceModal = lazy(() =>
  import("./components/CreateInstanceModal").then((m) => ({ default: m.CreateInstanceModal })),
);
const UpdateModal = lazy(() =>
  import("./components/UpdateModal").then((m) => ({ default: m.UpdateModal })),
);
const InstancePage = lazy(() =>
  import("./screens/InstancePage").then((m) => ({ default: m.InstancePage })),
);
const JavaScreen = lazy(() =>
  import("./screens/JavaScreen").then((m) => ({ default: m.JavaScreen })),
);
const SettingsScreen = lazy(() =>
  import("./screens/SettingsScreen").then((m) => ({ default: m.SettingsScreen })),
);
const SkinsScreen = lazy(() =>
  import("./screens/SkinsScreen").then((m) => ({ default: m.SkinsScreen })),
);

const ROUTE_TITLES: Record<AppRoute, { title: string; subtitle: string }> = {
  library: { title: "Biblioteca", subtitle: "Instâncias e lançamento rápido" },
  skins: { title: "Skins e Capes", subtitle: "Visualizador 3D, biblioteca local e perfil" },
  java: { title: "Java Runtimes", subtitle: "Detecção local e instalação Temurin" },
  settings: { title: "Configurações", subtitle: "Preferências globais, rede e contas" },
};

const INSTANCE_TAB_TITLES: Record<InstanceTab, string> = {
  console: "Logs e Console",
  overview: "Resumo",
  mods: "Mods",
  worlds: "Mundos Salvos",
  servers: "Servidores Salvos",
  resourcepacks: "Resourcepacks",
  shaders: "Shaders",
  datapacks: "Data Packs",
  screenshots: "Capturas de Tela",
  settings: "Configurações",
};

const VALID_INSTANCE_TABS = new Set<string>(Object.keys(INSTANCE_TAB_TITLES));

interface ChildWindowParams {
  instanceId: string;
  tab: InstanceTab;
}

function parseChildWindowParams(): ChildWindowParams | null {
  if (typeof window === "undefined") return null;
  const params = new URLSearchParams(window.location.search);
  if (params.get("window") !== "instance") return null;
  const instanceId = params.get("instanceId")?.trim();
  if (!instanceId) return null;
  const rawTab = params.get("tab")?.trim() ?? "";
  const tab: InstanceTab = VALID_INSTANCE_TABS.has(rawTab)
    ? (rawTab as InstanceTab)
    : "overview";
  return { instanceId, tab };
}

export function App() {
  const childWindow = useMemo(() => parseChildWindowParams(), []);
  const isChildWindow = childWindow !== null;
  const [route, setRoute] = useState<AppRoute>("library");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [activeInstanceId, setActiveInstanceId] = useState<string | null>(
    childWindow?.instanceId ?? null,
  );
  const [instanceTab, setInstanceTab] = useState<InstanceTab>(
    childWindow?.tab ?? "overview",
  );
  const [dataPackWorldFolder, setDataPackWorldFolder] = useState<string | null>(null);
  const [browsingModrinth, setBrowsingModrinth] = useState(false);
  const [instances, setInstances] = useState<InstanceSummary_Serialize[]>([]);
  const [accounts, setAccounts] = useState<Account_Serialize[]>([]);
  const [settings, setSettings] = useState<GlobalSettings_Serialize | null>(null);
  const [loading, setLoading] = useState(true);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [createOpen, setCreateOpen] = useState(false);
  const [requestedJavaMajor, setRequestedJavaMajor] = useState<number | null>(null);
  const [progressByInstance, setProgressByInstance] = useState<
    Record<string, TaskProgressEvent_Serialize | undefined>
  >({});
  const [logsByInstance, setLogsByInstance] = useState<
    Record<string, LogEntry_Serialize[]>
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
  const [pendingLowMemLaunch, setPendingLowMemLaunch] = useState<{
    instanceId: string;
    instanceName: string;
    mode: LaunchMode;
    quickPlayServer?: string;
    quickPlayWorld?: string;
    accountIdOverride?: string | null;
    check: SystemMemoryCheck_Serialize;
  } | null>(null);
  const launchTasksRef = useRef<Record<string, string>>({});
  const instancesRef = useRef<InstanceSummary_Serialize[]>([]);
  const accountsRef = useRef<Account_Serialize[]>([]);
  const executeCliActionRef = useRef<
    ((action: CliAction_Serialize, loadedInstances?: InstanceSummary_Serialize[], loadedAccounts?: Account_Serialize[]) => Promise<void>) | null
  >(null);
  const updateTaskIdRef = useRef<string | null>(null);
  const toastTimersRef = useRef<Record<string, number>>({});
  const toastCommitsRef = useRef<Record<string, (() => void | Promise<void>) | undefined>>({});
  const toastUndosRef = useRef<Record<string, (() => void | Promise<void>) | undefined>>({});

  const finalizeToast = useCallback((id: string, runCommit: boolean) => {
    const timer = toastTimersRef.current[id];
    if (timer) {
      window.clearTimeout(timer);
      delete toastTimersRef.current[id];
    }
    const commitFn = toastCommitsRef.current[id];
    delete toastCommitsRef.current[id];
    delete toastUndosRef.current[id];
    setToasts((prev) => prev.filter((t) => t.id !== id));
    if (runCommit && commitFn) {
      Promise.resolve(commitFn()).catch(() => {});
    }
  }, []);

  const pushToast = useCallback(
    (
      tone: ToastItem["tone"],
      title: string,
      message?: string,
      recovery?: RecoveryAction,
      options?: {
        undoLabel?: string;
        onUndo?: () => void | Promise<void>;
        onCommit?: () => void | Promise<void>;
      },
    ) => {
      const id = createTaskId("toast");
      if (options?.onCommit) toastCommitsRef.current[id] = options.onCommit;
      if (options?.onUndo) toastUndosRef.current[id] = options.onUndo;

      const durationMs = options?.onUndo ? 6000 : 4000;
      setToasts((prev) => {
        // Keep at most 2 simultaneous toasts; commit any evicted pending deletion cleanly.
        const evicted = prev.length >= 2 ? prev.slice(0, prev.length - 1) : [];
        for (const old of evicted) {
          const t = toastTimersRef.current[old.id];
          if (t) {
            window.clearTimeout(t);
            delete toastTimersRef.current[old.id];
          }
          const c = toastCommitsRef.current[old.id];
          delete toastCommitsRef.current[old.id];
          delete toastUndosRef.current[old.id];
          if (c) Promise.resolve(c()).catch(() => {});
        }
        return [
          ...prev.slice(-1),
          {
            id,
            tone,
            title,
            message,
            recovery,
            undoLabel: options?.undoLabel,
            onUndo: options?.onUndo,
          },
        ];
      });
      toastTimersRef.current[id] = window.setTimeout(() => {
        finalizeToast(id, true);
      }, durationMs);
    },
    [finalizeToast],
  );

  const dismissToast = useCallback(
    (id: string) => {
      finalizeToast(id, true);
    },
    [finalizeToast],
  );

  const flushPendingToastCommits = useCallback(() => {
    const pendingIds = Object.keys(toastCommitsRef.current);
    for (const id of pendingIds) {
      finalizeToast(id, true);
    }
  }, [finalizeToast]);

  const undoToast = useCallback((id: string) => {
    const timer = toastTimersRef.current[id];
    if (timer) {
      window.clearTimeout(timer);
      delete toastTimersRef.current[id];
    }
    const undoFn = toastUndosRef.current[id];
    delete toastCommitsRef.current[id];
    delete toastUndosRef.current[id];
    setToasts((prev) => prev.filter((t) => t.id !== id));
    if (undoFn) {
      Promise.resolve(undoFn()).catch(() => {});
    }
  }, []);

  const notifyAction = useCallback(
    (
      title: string,
      message?: string,
      options?: {
        onUndo?: () => void | Promise<void>;
        onCommit?: () => void | Promise<void>;
      },
    ) => {
      pushToast("info", title, message, undefined, options);
    },
    [pushToast],
  );

  const refreshInstances = useCallback(async () => {
    const instList = await api.instanceList();
    setInstances(instList);
  }, []);

  const refreshAccounts = useCallback(async () => {
    const list = await api.authListAccounts();
    setAccounts(list);
  }, []);

  const openInstance = useCallback(
    (id: string, tab: InstanceTab = "overview") => {
      if (isTauriRuntime() && !isChildWindow) {
        api.instanceWindowOpen(id, tab).catch((err) => {
          const parsed = normalizeCoreError(err);
          pushToast("error", parsed.title, parsed.message, parsed.recovery);
        });
        return;
      }
      setActiveInstanceId(id);
      setInstanceTab(tab);
      setBrowsingModrinth(false);
    },
    [isChildWindow, pushToast],
  );

  const exitInstance = useCallback(() => {
    setBrowsingModrinth(false);
    if (childWindow && isTauriRuntime()) {
      api.instanceWindowClose(childWindow.instanceId).catch(() => {});
      return;
    }
    setActiveInstanceId(null);
    setRoute("library");
  }, [childWindow]);

  useEffect(() => {
    let active = true;
    setLoading(true);
    Promise.all([
      api.getAppInfo(),
      api.instanceList(),
      api.authListAccounts(),
      api.settingsGet(),
    ])
      .then(([appInfo, instList, accList, globalSettings]) => {
        if (!active) return;
        setAppVersion(appInfo.coreVersion);
        instancesRef.current = instList;
        accountsRef.current = accList;
        setInstances(instList);
        setAccounts(accList);
        setSettings(globalSettings);
        // Consume any CLI launch action received at cold start (main window only)
        if (!isChildWindow) {
          api
            .cliTakePendingAction()
            .then((action) => {
              if (active && action) {
                executeCliActionRef.current?.(action, instList, accList);
              }
            })
            .catch(() => {
              // Ignore CLI pending action read errors
            });
        }
        // Background update check when autoCheck is enabled and interval elapsed (main window only)
        if (!isChildWindow && globalSettings.updates.autoCheck) {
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
        // Preload recent logs for crashed or running instances (including sessions recovered on boot)
        const maxPreload = globalSettings.console.maxLines || 5000;
        instList
          .filter((i) => i.runState === "running" || i.runState === "crashed")
          .forEach((i) => {
            api.launchGetRecentLogs(i.id, maxPreload).then((logs) => {
              if (active && logs.length > 0) {
                setLogsByInstance((prev) => {
                  const existing = prev[i.id] ?? [];
                  if (existing.length === 0) {
                    return { ...prev, [i.id]: logs };
                  }
                  const seen = new Set(logs.map((l) => l.seq));
                  const merged = [...logs, ...existing.filter((l) => !seen.has(l.seq))];
                  return {
                    ...prev,
                    [i.id]: merged.length > maxPreload ? merged.slice(-maxPreload) : merged,
                  };
                });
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
  }, [isChildWindow, pushToast]);

  // Listen for tab navigation events sent when main window refocuses an open instance window
  useEffect(() => {
    if (!childWindow) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    api
      .listenInstanceWindowNavigate((ev) => {
        if (!active || ev.instanceId !== childWindow.instanceId) return;
        const nextTab: InstanceTab = VALID_INSTANCE_TABS.has(ev.tab)
          ? (ev.tab as InstanceTab)
          : "overview";
        setBrowsingModrinth(false);
        setInstanceTab(nextTab);
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [childWindow]);

  const requestInstanceDelete = useCallback(
    (id: string, instanceName?: string | null) => {
      const removed = instancesRef.current.find((i) => i.id === id);
      setInstances((prev) => prev.filter((i) => i.id !== id));
      setActiveInstanceId((cur) => (cur === id ? null : cur));
      if (!isChildWindow) {
        setRoute((cur) => (cur === "library" ? cur : "library"));
      }
      notifyAction("Instância removida", instanceName ?? removed?.name, {
        onUndo: () => {
          if (removed) {
            setInstances((prev) =>
              prev.some((i) => i.id === removed.id) ? prev : [removed, ...prev],
            );
          } else {
            refreshInstances();
          }
        },
        onCommit: async () => {
          try {
            await api.instanceDelete(id, true);
            setInstances((prev) => prev.filter((i) => i.id !== id));
          } catch (err) {
            const parsed = normalizeCoreError(err);
            pushToast("error", parsed.title, parsed.message);
            refreshInstances();
          }
        },
      });
    },
    [isChildWindow, notifyAction, pushToast, refreshInstances],
  );

  // Main window: handle delete requests sent from child instance windows & keep list synced.
  useEffect(() => {
    if (isChildWindow) return;
    let active = true;
    let unlistenDelete: (() => void) | undefined;
    let unlistenList: (() => void) | undefined;

    api
      .listenInstanceDeleteRequest((ev) => {
        if (!active) return;
        requestInstanceDelete(ev.instanceId, ev.instanceName);
      })
      .then((fn) => {
        unlistenDelete = fn;
      });

    api
      .listenInstancesListChanged(() => {
        if (!active) return;
        refreshInstances().catch(() => {});
      })
      .then((fn) => {
        unlistenList = fn;
      });

    return () => {
      active = false;
      unlistenDelete?.();
      unlistenList?.();
    };
  }, [isChildWindow, refreshInstances, requestInstanceDelete]);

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
        if (ev.state === "crashed" && settings?.console.showOnError) {
          if (childWindow) {
            if (ev.instanceId === childWindow.instanceId) {
              setInstanceTab("console");
              setBrowsingModrinth(false);
            }
          } else if (isTauriRuntime()) {
            api.instanceWindowOpen(ev.instanceId, "console").catch(() => {});
          } else {
            setActiveInstanceId(ev.instanceId);
            setInstanceTab("console");
            setBrowsingModrinth(false);
          }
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
  }, [childWindow, settings?.console.showOnError]);

  // Listen for live logs from recovered running instances after app restart
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    const maxLines = settings?.console.maxLines ?? 5000;
    api
      .listenInstanceLogs((ev) => {
        if (!active || ev.entries.length === 0) return;
        setLogsByInstance((prev) => {
          const existing = prev[ev.instanceId] ?? [];
          const seen = new Set(existing.map((l) => l.seq));
          const fresh = ev.entries.filter((l) => !seen.has(l.seq));
          if (fresh.length === 0) return prev;
          const merged = [...existing, ...fresh];
          return {
            ...prev,
            [ev.instanceId]: merged.length > maxLines ? merged.slice(-maxLines) : merged,
          };
        });
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [settings?.console.maxLines]);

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

  const activeInstance = useMemo(
    () => (activeInstanceId ? instances.find((i) => i.id === activeInstanceId) ?? null : null),
    [instances, activeInstanceId],
  );

  useEffect(() => {
    instancesRef.current = instances;
  }, [instances]);

  useEffect(() => {
    accountsRef.current = accounts;
  }, [accounts]);

  useEffect(() => {
    if (settings?.theme) {
      applyAppTheme(settings.theme);
    }
  }, [settings?.theme]);

  const handleLaunch = useCallback(
    async (
      instanceId: string,
      mode: LaunchMode = "normal",
      quickPlayServer?: string,
      quickPlayWorld?: string,
      options?: {
        ignoreLowMemWarning?: boolean;
        accountIdOverride?: string | null;
      },
    ) => {
      if (!options?.ignoreLowMemWarning) {
        try {
          const check = await api.launchCheckMemory(instanceId);
          if (check.warningEnabled && check.lowMemory) {
            const target = instancesRef.current.find((i) => i.id === instanceId);
            setPendingLowMemLaunch({
              instanceId,
              instanceName: target?.name ?? instanceId,
              mode,
              quickPlayServer,
              quickPlayWorld,
              accountIdOverride: options?.accountIdOverride,
              check,
            });
            return;
          }
        } catch {
          // If system memory check fails, continue launching normally
        }
      }

      const taskId = createTaskId("launch");
      launchTasksRef.current[instanceId] = taskId;

      if (isTauriRuntime() && !isChildWindow) {
        api.instanceWindowOpen(instanceId, "console").catch(() => {});
      } else {
        setActiveInstanceId(instanceId);
        setInstanceTab("console");
        setBrowsingModrinth(false);
      }

      const resolvedAccountId =
        options?.accountIdOverride !== undefined
          ? options.accountIdOverride
          : activeAccount?.id ?? null;
      const preLaunchAccount =
        resolvedAccountId != null
          ? accountsRef.current.find((a) => a.id === resolvedAccountId) ?? null
          : null;

      const maxLines = settings?.console.maxLines ?? 5000;
      try {
        await api.launchInstance(
          {
            instanceId,
            accountId: resolvedAccountId,
            mode,
            quickPlayServer: quickPlayServer ?? null,
            quickPlayWorld: quickPlayWorld ?? null,
            ignoreLowMemWarning: options?.ignoreLowMemWarning ? true : undefined,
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

        if (
          mode === "normal" &&
          preLaunchAccount?.kind === "msa" &&
          preLaunchAccount.state !== "offline"
        ) {
          try {
            const refreshedAccounts = await api.authListAccounts();
            accountsRef.current = refreshedAccounts;
            setAccounts(refreshedAccounts);
            const updatedAcc = refreshedAccounts.find((a) => a.id === preLaunchAccount.id);
            if (updatedAcc?.state === "offline") {
              pushToast(
                "warn",
                "Conta iniciada em modo offline",
                `${updatedAcc.username} entrou em fallback offline por falha temporária de autenticação.`,
                { type: "open_accounts", label: "Abrir Contas" },
              );
            }
          } catch {
            // Ignore post-launch account refresh failure
          }
        }
      } catch (err) {
        const parsed = normalizeCoreError(err);
        if (parsed.code !== "CANCELLED") {
          pushToast("error", parsed.title, parsed.message, parsed.recovery);
        }
        setProgressByInstance((prev) => ({ ...prev, [instanceId]: undefined }));
      }
    },
    [activeAccount?.id, isChildWindow, pushToast, settings?.console.maxLines],
  );

  const executeCliAction = useCallback(
    async (
      action: CliAction_Serialize,
      loadedInstances?: InstanceSummary_Serialize[],
      loadedAccounts?: Account_Serialize[],
    ) => {
      const targetKey = action.launchInstance?.trim();
      if (!targetKey) return;

      const currentInstances = loadedInstances ?? instancesRef.current;
      const target =
        currentInstances.find((i) => i.id === targetKey) ??
        currentInstances.find((i) => i.name.toLowerCase() === targetKey.toLowerCase());

      if (!target) {
        pushToast(
          "warn",
          "Instância não encontrada",
          `Nenhuma instância correspondente a "${targetKey}".`,
        );
        return;
      }

      let mode: LaunchMode = "normal";
      let accountIdOverride: string | null | undefined = undefined;
      const offlineUser = action.offlineUsername?.trim();
      if (offlineUser) {
        mode = "offline";
        const currentAccounts = loadedAccounts ?? accountsRef.current;
        const existingOffline = currentAccounts.find(
          (a) => a.kind === "offline" && a.username.toLowerCase() === offlineUser.toLowerCase(),
        );
        if (existingOffline) {
          accountIdOverride = existingOffline.id;
        } else {
          try {
            const created = await api.authAddOfflineAccount(offlineUser);
            accountIdOverride = created.id;
            const refreshed = await api.authListAccounts();
            accountsRef.current = refreshed;
            setAccounts(refreshed);
          } catch (err) {
            const parsed = normalizeCoreError(err);
            pushToast("error", parsed.title, parsed.message);
            return;
          }
        }
      }

      if (isTauriRuntime() && !isChildWindow) {
        api.instanceWindowOpen(target.id, "console").catch(() => {});
      } else {
        setActiveInstanceId(target.id);
        setInstanceTab("console");
        setBrowsingModrinth(false);
      }

      await handleLaunch(
        target.id,
        mode,
        action.server ?? undefined,
        action.world ?? undefined,
        { accountIdOverride },
      );
    },
    [handleLaunch, isChildWindow, pushToast],
  );

  useEffect(() => {
    executeCliActionRef.current = executeCliAction;
  }, [executeCliAction]);

  // Listen for single-instance CLI actions forwarded via IPC (main window only)
  useEffect(() => {
    if (isChildWindow) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    api
      .listenCliAction((action) => {
        if (active) {
          executeCliActionRef.current?.(action);
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [isChildWindow]);

  const handleStop = useCallback(
    async (instanceId: string) => {
      try {
        await api.launchKillInstance(instanceId);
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
        await api.authSetActiveAccount(accountId);
        await refreshAccounts();
      } catch (err) {
        const parsed = normalizeCoreError(err);
        pushToast("error", parsed.title, parsed.message);
      }
    },
    [pushToast, refreshAccounts],
  );

  const handleRecovery = useCallback((action: RecoveryAction) => {
    setActiveInstanceId(null);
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

  const handleCheckUpdates = useCallback(
    async (includePrerelease: boolean | null = null) => {
      setCheckingUpdate(true);
      setUpdateError(null);
      try {
        const res = await api.updaterCheck(includePrerelease);
        setUpdateCheck(res);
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
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setUpdateError(parsed);
        pushToast("error", parsed.title, parsed.message);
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
  const fullHeightMain =
    Boolean(activeInstance) &&
    (instanceTab === "console" ||
      instanceTab === "mods" ||
      instanceTab === "resourcepacks" ||
      instanceTab === "shaders" ||
      (instanceTab === "datapacks" && browsingModrinth));

  const dockBackLabel = browsingModrinth
    ? `Voltar para ${INSTANCE_TAB_TITLES[instanceTab]}`
    : isChildWindow
      ? "Fechar janela"
      : "Voltar para Biblioteca";

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-onyx-canvas text-onyx-ink">
      {/* Kinetic Dock (64px) */}
      <KineticDock
        route={route}
        inInstance={Boolean(activeInstance)}
        instanceTab={instanceTab}
        backLabel={dockBackLabel}
        onNavigateGlobal={(next) => {
          setBrowsingModrinth(false);
          setActiveInstanceId(null);
          setRoute(next);
        }}
        onSelectInstanceTab={(tab) => {
          setBrowsingModrinth(false);
          setInstanceTab(tab);
        }}
        onExitInstance={() => {
          if (browsingModrinth) {
            setBrowsingModrinth(false);
          } else {
            exitInstance();
          }
        }}
        onOpenCommandPalette={() => setCmdOpen(true)}
        activeAccount={activeAccount}
        updateAvailable={Boolean(visibleUpdateRelease)}
        onOpenAccounts={() => {
          setBrowsingModrinth(false);
          setActiveInstanceId(null);
          setSettingsTab("accounts");
          setRoute("settings");
        }}
      />

      {/* Right Main Column */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Top Utility Bar (52px) */}
        <header className="flex h-[52px] shrink-0 items-center justify-between gap-4 border-b border-onyx-border bg-onyx-canvas px-6">
          {activeInstance ? (
            <div className="flex min-w-0 items-center gap-3">
              <div className="onyx-facet flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-accent">
                <InstanceCrestIcon iconKey={activeInstance.iconKey} size={16} />
              </div>
              <h1 className="truncate text-sm font-bold tracking-tight text-onyx-ink">
                {activeInstance.name}
              </h1>
              <span className="font-mono-tech hidden text-xs text-onyx-secondary sm:inline">
                {activeInstance.minecraftVersion}
              </span>
              <span
                className="font-mono-tech hidden text-xs sm:inline"
                style={{ color: getLoaderMeta(activeInstance.loader).color }}
              >
                {getLoaderMeta(activeInstance.loader).label}
              </span>
              <span className="hidden h-4 w-px bg-onyx-border md:inline-block" aria-hidden="true" />
              <span className="hidden text-xs font-medium text-onyx-muted md:inline">
                {INSTANCE_TAB_TITLES[instanceTab]}
              </span>
            </div>
          ) : (
            <div className="flex min-w-0 items-center gap-3">
              <OnyxPixelWordmark className="hidden text-onyx-accent sm:inline" />
              <span className="hidden h-4 w-px bg-onyx-border sm:inline-block" aria-hidden="true" />
              <h1 className="truncate text-base font-bold tracking-tight text-onyx-ink">
                {headerInfo.title}
              </h1>
              <span className="hidden text-xs text-onyx-muted md:inline">
                {route === "library"
                  ? `${instances.length} ${instances.length === 1 ? "instância" : "instâncias"}`
                  : headerInfo.subtitle}
              </span>
            </div>
          )}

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
              <span className="hidden lg:inline">Comandos rápidos...</span>
              <kbd className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                Ctrl+K
              </kbd>
            </button>

            {activeInstance ? (
              <>
                <button
                  type="button"
                  onClick={() => handleOpenFolder(activeInstance.id)}
                  title="Abrir pasta da instância"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                >
                  <FolderOpen size={14} />
                </button>
                <LaunchButton
                  runState={activeInstance.runState}
                  progress={progressByInstance[activeInstance.id]}
                  compact
                  onLaunch={() => handleLaunch(activeInstance.id)}
                  onStop={() => handleStop(activeInstance.id)}
                  onCancel={() => handleCancelLaunch(activeInstance.id)}
                />
              </>
            ) : (
              <button
                type="button"
                onClick={() => setCreateOpen(true)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
              >
                <Plus size={14} strokeWidth={2.2} />
                <span>Nova Instância</span>
              </button>
            )}
          </div>
        </header>

        {/* Scrollable Screen Area */}
        <main className={`min-h-0 flex-1 ${fullHeightMain ? "overflow-hidden" : "overflow-y-auto"}`}>
          <Suspense
            fallback={
              <div className="flex h-full items-center justify-center text-xs text-muted">
                Carregando...
              </div>
            }
          >
            {activeInstance ? (
              <InstancePage
              instance={activeInstance}
              tab={instanceTab}
              initialDataPackWorld={dataPackWorldFolder}
              browsingModrinth={browsingModrinth}
              onSetBrowsingModrinth={(open) => {
                if (open) flushPendingToastCommits();
                setBrowsingModrinth(open);
              }}
              onOpenWorldDataPacks={(worldFolder) => {
                setBrowsingModrinth(false);
                setDataPackWorldFolder(worldFolder);
                setInstanceTab("datapacks");
              }}
              globalSettings={settings}
              progress={progressByInstance[activeInstance.id]}
              logs={logsByInstance[activeInstance.id] ?? []}
              queueItems={contentQueue}
              onSelectTab={(tab) => {
                setBrowsingModrinth(false);
                setInstanceTab(tab);
              }}
              onLaunch={(mode, server, world) =>
                handleLaunch(activeInstance.id, mode, server, world)
              }
              onStop={() => handleStop(activeInstance.id)}
              onCancelLaunch={() => handleCancelLaunch(activeInstance.id)}
              onOpenFolder={() => handleOpenFolder(activeInstance.id)}
              onClearLogs={() =>
                setLogsByInstance((prev) => ({ ...prev, [activeInstance.id]: [] }))
              }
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
              onUpdated={refreshInstances}
              onOpenCloned={(manifest) => {
                refreshInstances();
                if (isTauriRuntime() && isChildWindow) {
                  api.instanceWindowOpen(manifest.id, "overview").catch(() => {});
                } else {
                  setActiveInstanceId(manifest.id);
                  setInstanceTab("overview");
                  setBrowsingModrinth(false);
                }
              }}
              onDeleted={(id) => {
                const removed = instancesRef.current.find((i) => i.id === id);
                if (isChildWindow && isTauriRuntime()) {
                  api
                    .emitInstanceDeleteRequest(id, removed?.name ?? null)
                    .finally(() => {
                      api.instanceWindowClose(id).catch(() => {});
                    });
                  return;
                }
                requestInstanceDelete(id, removed?.name ?? null);
              }}
              onNotify={notifyAction}
            />
          ) : isChildWindow ? (
            <div className="flex h-full flex-col items-center justify-center gap-3 text-xs text-onyx-muted">
              {loading ? (
                <span>Carregando instância...</span>
              ) : (
                <>
                  <span>Instância não encontrada.</span>
                  <button
                    type="button"
                    onClick={exitInstance}
                    className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 py-1.5 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong"
                  >
                    Fechar janela
                  </button>
                </>
              )}
            </div>
          ) : (
            <>
              {route === "library" ? (
                <LibraryScreen
                  instances={instances}
                  loading={loading}
                  progressByInstance={progressByInstance}
                  onLaunch={(id) => handleLaunch(id)}
                  onStop={handleStop}
                  onCancelLaunch={handleCancelLaunch}
                  onInspect={(id) => openInstance(id, "overview")}
                  onOpenFolder={handleOpenFolder}
                  onOpenConsole={(id) => openInstance(id, "console")}
                  onCreateInstance={() => setCreateOpen(true)}
                />
              ) : null}

              {route === "skins" ? (
                <SkinsScreen
                  accounts={accounts}
                  onRefreshAccounts={refreshAccounts}
                  onOpenAccountsSettings={() => {
                    setSettingsTab("accounts");
                    setRoute("settings");
                  }}
                  onNotify={(title, msg, opts) => notifyAction(title, msg, opts)}
                />
              ) : null}

              {route === "java" ? (
                <JavaScreen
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
                  onNotify={notifyAction}
                />
              ) : null}
            </>
          )}
          </Suspense>
        </main>
      </div>

      {/* Overlays */}
      <Suspense fallback={null}>
        {createOpen ? (
          <CreateInstanceModal
            open={createOpen}
            onClose={() => setCreateOpen(false)}
            onCreated={async (manifest) => {
              await refreshInstances();
              openInstance(manifest.id, "overview");
            }}
          />
        ) : null}

        {cmdOpen ? (
          <CommandPalette
            open={cmdOpen}
            onClose={() => setCmdOpen(false)}
            instances={instances}
            accounts={accounts}
            onLaunchInstance={(id) => handleLaunch(id)}
            onOpenInstanceFolder={handleOpenFolder}
            onInspectInstance={(id) => openInstance(id, "overview")}
            onNavigate={(next) => {
              setActiveInstanceId(null);
              setRoute(next);
            }}
            onOpenCreateInstance={() => setCreateOpen(true)}
            onSwitchAccount={handleSwitchAccount}
            updateAvailableVersion={visibleUpdateRelease?.version ?? null}
            onOpenUpdates={() => {
              if (visibleUpdateRelease) {
                setUpdateModalOpen(true);
              } else {
                setActiveInstanceId(null);
                setSettingsTab("updates");
                setRoute("settings");
                handleCheckUpdates(null);
              }
            }}
          />
        ) : null}

        {updateModalOpen ? (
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
        ) : null}
      </Suspense>

      <LowMemoryConfirmModal
        open={Boolean(pendingLowMemLaunch)}
        instanceName={pendingLowMemLaunch?.instanceName ?? ""}
        check={pendingLowMemLaunch?.check ?? null}
        onCancel={() => setPendingLowMemLaunch(null)}
        onAdjustMemory={() => {
          const targetId = pendingLowMemLaunch?.instanceId;
          setPendingLowMemLaunch(null);
          if (targetId) {
            openInstance(targetId, "settings");
          } else {
            setSettingsTab("general");
            setRoute("settings");
          }
        }}
        onProceed={() => {
          const pending = pendingLowMemLaunch;
          setPendingLowMemLaunch(null);
          if (pending) {
            handleLaunch(
              pending.instanceId,
              pending.mode,
              pending.quickPlayServer,
              pending.quickPlayWorld,
              {
                ignoreLowMemWarning: true,
                accountIdOverride: pending.accountIdOverride,
              },
            );
          }
        }}
      />

      <ToastHost
        toasts={toasts}
        onDismiss={dismissToast}
        onUndo={undoToast}
        onRecover={handleRecovery}
      />
    </div>
  );
}
