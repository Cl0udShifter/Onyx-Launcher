import { Suspense, lazy } from "react";
import type {
  ContentQueueItem_Serialize,
  GlobalSettings_Serialize,
  InstanceManifest_Serialize,
  InstanceSummary_Serialize,
  LaunchMode,
  LogEntry_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import type { InstanceTab } from "../components/KineticDock";

const InstanceDataPacksView = lazy(() =>
  import("./instance/InstanceDataPacksView").then((m) => ({ default: m.InstanceDataPacksView })),
);
const InstanceLogsView = lazy(() =>
  import("./instance/InstanceLogsView").then((m) => ({ default: m.InstanceLogsView })),
);
const InstanceModsView = lazy(() =>
  import("./instance/InstanceModsView").then((m) => ({ default: m.InstanceModsView })),
);
const InstanceOverviewView = lazy(() =>
  import("./instance/InstanceOverviewView").then((m) => ({ default: m.InstanceOverviewView })),
);
const InstancePacksView = lazy(() =>
  import("./instance/InstancePacksView").then((m) => ({ default: m.InstancePacksView })),
);
const InstanceScreenshotsView = lazy(() =>
  import("./instance/InstanceScreenshotsView").then((m) => ({
    default: m.InstanceScreenshotsView,
  })),
);
const InstanceServersView = lazy(() =>
  import("./instance/InstanceServersView").then((m) => ({ default: m.InstanceServersView })),
);
const InstanceSettingsView = lazy(() =>
  import("./instance/InstanceSettingsView").then((m) => ({ default: m.InstanceSettingsView })),
);
const InstanceWorldsView = lazy(() =>
  import("./instance/InstanceWorldsView").then((m) => ({ default: m.InstanceWorldsView })),
);

interface InstancePageProps {
  instance: InstanceSummary_Serialize;
  tab: InstanceTab;
  initialDataPackWorld: string | null;
  browsingModrinth: boolean;
  onSetBrowsingModrinth: (open: boolean) => void;
  onOpenWorldDataPacks: (worldFolder: string) => void;
  globalSettings: GlobalSettings_Serialize | null;
  progress?: TaskProgressEvent_Serialize;
  logs: LogEntry_Serialize[];
  queueItems: ContentQueueItem_Serialize[];
  onSelectTab: (tab: InstanceTab) => void;
  onLaunch: (mode?: LaunchMode, quickPlayServer?: string, quickPlayWorld?: string) => void;
  onStop: () => void;
  onCancelLaunch: () => void;
  onOpenFolder: () => void;
  onClearLogs: () => void;
  onCancelQueueItem: (taskId: string) => void;
  onClearFinishedQueue: (instanceId: string | null) => void;
  onUpdated: () => void;
  onOpenCloned?: (manifest: InstanceManifest_Serialize) => void;
  onDeleted: (id: string) => void;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

export function InstancePage({
  instance,
  tab,
  initialDataPackWorld,
  browsingModrinth,
  onSetBrowsingModrinth,
  onOpenWorldDataPacks,
  globalSettings,
  progress,
  logs,
  queueItems,
  onSelectTab,
  onLaunch,
  onStop,
  onCancelLaunch,
  onOpenFolder,
  onClearLogs,
  onCancelQueueItem,
  onClearFinishedQueue,
  onUpdated,
  onOpenCloned,
  onDeleted,
  onNotify,
}: InstancePageProps) {
  const renderTab = () => {
    switch (tab) {
    case "console":
      return (
        <InstanceLogsView
          instance={instance}
          logs={logs}
          onClearLogs={onClearLogs}
        />
      );

    case "overview":
      return (
        <InstanceOverviewView
          instance={instance}
          progress={progress}
          onLaunch={(mode, server, world) => onLaunch(mode, server, world)}
          onStop={onStop}
          onCancelLaunch={onCancelLaunch}
          onOpenFolder={onOpenFolder}
          onSelectTab={onSelectTab}
          onUpdated={onUpdated}
        />
      );

    case "mods":
      return (
        <InstanceModsView
          instance={instance}
          browsingModrinth={browsingModrinth}
          onSetBrowsingModrinth={onSetBrowsingModrinth}
          queueItems={queueItems}
          onCancelQueueItem={onCancelQueueItem}
          onClearFinishedQueue={onClearFinishedQueue}
          onNotify={onNotify}
        />
      );

    case "worlds":
      return (
        <InstanceWorldsView
          instance={instance}
          onQuickPlayWorld={(folderName) => onLaunch("normal", undefined, folderName)}
          onOpenDataPacks={onOpenWorldDataPacks}
          onNotify={onNotify}
        />
      );

    case "servers":
      return (
        <InstanceServersView
          instance={instance}
          onQuickPlayServer={(ip) => onLaunch("normal", ip, undefined)}
          onNotify={onNotify}
        />
      );

    case "resourcepacks":
      return (
        <InstancePacksView
          key={`${instance.id}_resourcepack`}
          instance={instance}
          kind="resourcepack"
          browsingModrinth={browsingModrinth}
          onSetBrowsingModrinth={onSetBrowsingModrinth}
          queueItems={queueItems}
          onCancelQueueItem={onCancelQueueItem}
          onClearFinishedQueue={onClearFinishedQueue}
          onNotify={onNotify}
        />
      );

    case "shaders":
      return (
        <InstancePacksView
          key={`${instance.id}_shader`}
          instance={instance}
          kind="shader"
          browsingModrinth={browsingModrinth}
          onSetBrowsingModrinth={onSetBrowsingModrinth}
          queueItems={queueItems}
          onCancelQueueItem={onCancelQueueItem}
          onClearFinishedQueue={onClearFinishedQueue}
          onNotify={onNotify}
        />
      );

    case "datapacks":
      return (
        <InstanceDataPacksView
          instance={instance}
          initialWorldFolder={initialDataPackWorld}
          browsing={browsingModrinth}
          onSetBrowsing={onSetBrowsingModrinth}
          queueItems={queueItems}
          onCancelQueueItem={onCancelQueueItem}
          onClearFinishedQueue={onClearFinishedQueue}
          onNotify={onNotify}
        />
      );

    case "screenshots":
      return <InstanceScreenshotsView instance={instance} onNotify={onNotify} />;

    case "settings":
      return (
        <InstanceSettingsView
          instance={instance}
          globalSettings={globalSettings}
          onUpdated={onUpdated}
          onOpenCloned={onOpenCloned}
          onDeleted={onDeleted}
          onNotify={onNotify}
        />
      );
    }
  };

  return (
    <Suspense
      fallback={
        <div className="flex h-full items-center justify-center text-xs text-muted">
          Carregando...
        </div>
      }
    >
      {renderTab()}
    </Suspense>
  );
}
