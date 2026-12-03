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
import { InstanceDataPacksView } from "./instance/InstanceDataPacksView";
import { InstanceLogsView } from "./instance/InstanceLogsView";
import { InstanceModsView } from "./instance/InstanceModsView";
import { InstanceOverviewView } from "./instance/InstanceOverviewView";
import { InstancePacksView } from "./instance/InstancePacksView";
import { InstanceScreenshotsView } from "./instance/InstanceScreenshotsView";
import { InstanceServersView } from "./instance/InstanceServersView";
import { InstanceSettingsView } from "./instance/InstanceSettingsView";
import { InstanceWorldsView } from "./instance/InstanceWorldsView";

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
}
