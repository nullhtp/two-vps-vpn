import { type FormEvent, useState } from "react";
import { Button } from "@/components/ui/Button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/Dialog";
import { Disclosure } from "@/components/ui/Disclosure";
import { PasswordInput } from "@/components/ui/Input";
import { useApp } from "@/context/AppContext";

export function AuthPromptModal() {
  const { authPrompt, respondAuthPrompt, tr } = useApp();
  const [secret, setSecret] = useState("");

  if (!authPrompt) return null;

  const roleTitle = authPrompt.role === "A" ? tr("server_a_title") : tr("server_b_title");

  if (authPrompt.kind === "host_key") {
    return (
      <Dialog
        open
        closeOnBackdrop={false}
        onClose={() => void respondAuthPrompt({ cancel: true })}
        closeLabel={tr("cancel")}
      >
        <DialogHeader>
          <DialogTitle>{tr("auth_hostkey_title")}</DialogTitle>
          <DialogDescription>
            {roleTitle} · <span className="font-mono">{authPrompt.host}</span>
          </DialogDescription>
        </DialogHeader>
        <p className="mt-3 text-sm text-muted-foreground">{tr("auth_hostkey_body")}</p>
        {authPrompt.fingerprint && (
          <Disclosure summary={tr("tech_details")} className="mt-3">
            <pre className="m-0 whitespace-pre-wrap break-all font-mono text-xs text-muted-foreground">
              {authPrompt.fingerprint}
            </pre>
          </Disclosure>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={() => void respondAuthPrompt({ cancel: true })}>
            {tr("cancel")}
          </Button>
          <Button variant="default" onClick={() => void respondAuthPrompt({ trust: true })}>
            {tr("auth_trust_btn")}
          </Button>
        </DialogFooter>
      </Dialog>
    );
  }

  const title =
    authPrompt.kind === "sudo"
      ? tr("auth_sudo_title")
      : authPrompt.kind === "passphrase"
        ? tr("auth_passphrase_title")
        : tr("auth_password_title");

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    const val = secret;
    setSecret("");
    void respondAuthPrompt({ value: val });
  };

  return (
    <Dialog
      open
      closeOnBackdrop={false}
      onClose={() => {
        setSecret("");
        void respondAuthPrompt({ cancel: true });
      }}
      closeLabel={tr("cancel")}
    >
      <form onSubmit={handleSubmit}>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>
            {roleTitle} · <span className="font-mono">{authPrompt.host}</span>
          </DialogDescription>
        </DialogHeader>
        <div className="mt-4">
          <PasswordInput
            autoFocus
            required
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            toggleLabel={tr("show_pass")}
          />
        </div>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => {
              setSecret("");
              void respondAuthPrompt({ cancel: true });
            }}
          >
            {tr("cancel")}
          </Button>
          <Button type="submit" variant="default">
            {tr("auth_submit")}
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}
