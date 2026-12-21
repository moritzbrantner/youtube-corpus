import { Settings } from "lucide-react";
import * as React from "react";

import { Badge, Button, type ThemeMode, ThemeModeSwitch } from "@moritzbrantner/ui";
import {
  Navbar,
  NavbarActions,
  PageActions,
  PageDescription,
  PageHeader,
  PageShell,
  PageTitle,
} from "@moritzbrantner/ui/shell";
import { ConnectionSheet } from "./app/features/legacy/ConnectionSheet";
import { SearchPage } from "./app/features/legacy/SearchPage";
import { TranscriptContextDrawer } from "./app/features/legacy/TranscriptContextDrawer";
import { useCorpusConnection } from "./app/features/legacy/use-corpus-connection";
import { useTranscriptContext } from "./app/features/legacy/use-transcript-context";
import { useTranscriptSearch } from "./app/features/legacy/use-transcript-search";

const themeStorageKey = "youtube-corpus-theme-mode";

// Sources and downloaded files live in the corpus workspace (#161). This view keeps only the
// corpus-wide transcript search; its navigation points at the canonical pages.
const navigationGroups = [
  {
    id: "corpus",
    label: "Corpus",
    items: [
      { id: "search", label: "Transcript search", href: "#legacy" },
      { id: "sources", label: "Sources", href: "/sources" },
      { id: "videos", label: "Videos", href: "/videos" },
    ],
  },
];

function getInitialThemeMode(): ThemeMode {
  if (typeof window === "undefined") {
    return "light";
  }

  const storedMode = window.localStorage.getItem(themeStorageKey);
  if (storedMode === "light" || storedMode === "dark") {
    return storedMode;
  }

  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyThemeMode(mode: ThemeMode) {
  document.documentElement.classList.toggle("dark", mode === "dark");
  document.documentElement.style.colorScheme = mode;
}

export default function App() {
  const [themeMode, setThemeMode] = React.useState<ThemeMode>(getInitialThemeMode);
  const [settingsOpen, setSettingsOpen] = React.useState(false);
  const connection = useCorpusConnection();
  const { connectionReady, connectionBadge } = connection;
  const search = useTranscriptSearch();
  const context = useTranscriptContext();
  const openSettings = React.useCallback(() => setSettingsOpen(true), []);

  React.useLayoutEffect(() => {
    applyThemeMode(themeMode);
    window.localStorage.setItem(themeStorageKey, themeMode);
  }, [themeMode]);

  const themeModeSwitchProps = {
    mode: themeMode,
    onModeChange: setThemeMode,
  };

  return (
    <PageShell background="muted" maxWidth="wide">
      <Navbar
        brand={<span className="font-semibold">YouTube Corpus</span>}
        groups={navigationGroups}
        activeItemId="search"
        defaultOpenGroupId={null}
        actionSlot={
          <NavbarActions
            notificationMenu={{
              unreadCount: connectionReady ? 0 : 1,
              items: connectionReady
                ? [{ id: "database", title: "Corpus database ready", meta: "Ready" }]
                : [{ id: "database", title: "Connection needs attention", unread: true }],
            }}
            accountMenu={{
              user: { name: "Local Corpus", email: "local web UI", initials: "YC" },
              items: [{ id: "postgres", label: "Postgres corpus" }],
            }}
            themeModeSwitch={themeModeSwitchProps}
          />
        }
      />

      <PageHeader>
        <div className="grid min-w-0 gap-2">
          <PageTitle>Transcript search</PageTitle>
          <PageDescription>
            Query the local Postgres corpus with full-text, semantic, or hybrid retrieval.
          </PageDescription>
        </div>
        <PageActions>
          <Badge variant={connectionBadge.variant}>{connectionBadge.label}</Badge>
          <Button type="button" variant="outline" onClick={() => setSettingsOpen(true)}>
            <Settings className="size-4" aria-hidden="true" />
            Settings
          </Button>
          <ThemeModeSwitch {...themeModeSwitchProps} />
        </PageActions>
      </PageHeader>

      <ConnectionSheet open={settingsOpen} onOpenChange={setSettingsOpen} connection={connection} />

      <SearchPage
        search={search}
        connection={connection}
        onOpenSettings={openSettings}
        onOpenContext={context.openContext}
      />

      <TranscriptContextDrawer context={context} />
    </PageShell>
  );
}
