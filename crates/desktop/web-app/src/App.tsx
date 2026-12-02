import { Loader2 } from "lucide-react";
import { Redirect, Route, Switch } from "wouter";
import { AuthPromptModal } from "@/components/AuthPromptModal";
import { Topbar } from "@/components/Topbar";
import { Card, CardContent } from "@/components/ui/Card";
import { Toaster } from "@/components/ui/Toaster";
import { AppProvider, useApp } from "@/context/AppContext";
import { BackupPage } from "@/pages/BackupPage";
import { ClosedPage } from "@/pages/ClosedPage";
import { DevicesPage } from "@/pages/DevicesPage";
import { RoutePage } from "@/pages/RoutePage";
import { SettingsPage } from "@/pages/SettingsPage";
import { SetupPage } from "@/pages/SetupPage";
import { WelcomePage } from "@/pages/WelcomePage";

function AppShell() {
  const { booting, bootError, closed, configured, toasts } = useApp();

  if (booting) {
    return (
      <div className="flex min-h-screen items-center justify-center p-6">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    );
  }

  if (bootError) {
    return (
      <div className="mx-auto max-w-md px-4 py-20">
        <Card>
          <CardContent className="text-center text-sm text-destructive py-8">
            {bootError}
          </CardContent>
        </Card>
      </div>
    );
  }

  if (closed) {
    return (
      <main>
        <ClosedPage />
      </main>
    );
  }

  return (
    <div className="min-h-screen flex flex-col">
      <Topbar />
      <main className="flex-1">
        <Switch>
          <Route path="/welcome" component={WelcomePage} />
          <Route path="/setup" component={SetupPage} />
          <Route path="/devices" component={DevicesPage} />
          <Route path="/route" component={RoutePage} />
          <Route path="/backup" component={BackupPage} />
          <Route path="/settings" component={SettingsPage} />
          <Route path="/closed" component={ClosedPage} />
          <Route>
            <Redirect to={configured ? "/devices" : "/welcome"} />
          </Route>
        </Switch>
      </main>
      <AuthPromptModal />
      <Toaster toasts={toasts} />
    </div>
  );
}

export function App() {
  return (
    <AppProvider>
      <AppShell />
    </AppProvider>
  );
}
