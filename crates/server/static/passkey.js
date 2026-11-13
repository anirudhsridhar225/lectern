// Passkey sign-in and registration for the hosted pages (WebAuthn).
(() => {
  if (!window.PublicKeyCredential) return;
  const b64u = {
    enc: (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""),
    dec: (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((s.length + 3) % 4)), (c) => c.charCodeAt(0)),
  };
  const showError = (msg) => {
    const el = document.querySelector("[data-passkey-error]");
    if (el) { el.textContent = msg; el.hidden = false; }
  };
  const post = async (url, body) => {
    const r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body ?? {}), credentials: "same-origin" });
    const data = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(data.error || "Something went wrong.");
    return data;
  };
  const cancelled = (e) => e && (e.name === "NotAllowedError" || e.name === "AbortError");

  const login = document.querySelector("[data-passkey-login]");
  if (login) {
    login.hidden = false;
    login.addEventListener("click", async () => {
      try {
        const { challenge_id, options } = await post("/passkey/login/start");
        const pk = options.publicKey;
        pk.challenge = b64u.dec(pk.challenge);
        (pk.allowCredentials || []).forEach((c) => (c.id = b64u.dec(c.id)));
        const cred = await navigator.credentials.get({ publicKey: pk });
        const r = cred.response;
        const { redirect } = await post("/passkey/login/finish", {
          challenge_id,
          credential: {
            id: cred.id, rawId: b64u.enc(cred.rawId), type: cred.type, extensions: {},
            response: {
              authenticatorData: b64u.enc(r.authenticatorData), clientDataJSON: b64u.enc(r.clientDataJSON),
              signature: b64u.enc(r.signature), userHandle: r.userHandle ? b64u.enc(r.userHandle) : null,
            },
          },
        });
        location.href = redirect;
      } catch (e) {
        if (!cancelled(e)) showError(e.message || "Passkey sign-in failed.");
      }
    });
  }

  const reg = document.querySelector("[data-passkey-register]");
  if (reg) {
    reg.hidden = false;
    reg.addEventListener("click", async () => {
      try {
        const { challenge_id, options } = await post("/passkey/register/start");
        const pk = options.publicKey;
        pk.challenge = b64u.dec(pk.challenge);
        pk.user.id = b64u.dec(pk.user.id);
        (pk.excludeCredentials || []).forEach((c) => (c.id = b64u.dec(c.id)));
        const cred = await navigator.credentials.create({ publicKey: pk });
        const name = prompt("Name this passkey (e.g. “MacBook” or “Phone”)", "") || "";
        await post("/passkey/register/finish", {
          challenge_id, name,
          credential: {
            id: cred.id, rawId: b64u.enc(cred.rawId), type: cred.type, extensions: {},
            response: { attestationObject: b64u.enc(cred.response.attestationObject), clientDataJSON: b64u.enc(cred.response.clientDataJSON) },
          },
        });
        location.reload();
      } catch (e) {
        if (!cancelled(e)) showError(e.message || "Couldn't add the passkey.");
      }
    });
  }
})();
