/* LocalSend Web for Umbrel — client for the localsend-web backend. */
(() => {
  const $ = (sel) => document.querySelector(sel);
  const $$ = (sel) => Array.from(document.querySelectorAll(sel));

  const state = {
    data: null,
    peers: [],
    transfers: [],
    pending: [],
    files: [],
    filesMeta: null,
    selectedPeer: null,
    pickedFiles: [],
    view: "send",
    settingsDirty: false,
    refreshTimer: null,
    loading: false,
  };

  const viewMeta = {
    send: ["Enviar", "Comparte ficheros y mensajes con dispositivos de tu red"],
    receive: ["Recibir", "Estado del receptor y solicitudes entrantes"],
    files: ["Ficheros", "Descarga lo que han enviado a tu Umbrel"],
    settings: ["Ajustes", "Alias, PIN, almacenamiento e historial"],
  };

  const quickSaveLabels = {
    all: "Aceptar todo",
    paired: "Solo conocidos",
    off: "Preguntar",
  };

  const statusLabels = {
    preparing: "Preparando",
    sending: "Enviando",
    receiving: "Recibiendo",
    done: "Completado",
    error: "Error",
    declined: "Rechazado",
    cancelled: "Cancelado",
    pin_required: "PIN requerido",
    pending: "Pendiente",
  };

  function esc(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#039;");
  }

  function formatBytes(bytes) {
    const value = Number(bytes || 0);
    if (value < 1000) return `${value} B`;
    const units = ["KB", "MB", "GB", "TB"];
    let size = value;
    let unit = -1;
    while (size >= 1000 && unit < units.length - 1) {
      size /= 1000;
      unit += 1;
    }
    return `${size.toFixed(1)} ${units[unit]}`;
  }

  function formatDate(secs) {
    if (!secs) return "—";
    try {
      return new Date(secs * 1000).toLocaleString();
    } catch {
      return "—";
    }
  }

  async function api(path, options = {}) {
    const response = await fetch(path, {
      ...options,
      headers: {
        ...(options.body && !(options.body instanceof FormData)
          ? { "Content-Type": "application/json" }
          : {}),
        ...(options.headers || {}),
      },
    });
    if (!response.ok) {
      let message = `${response.status} ${response.statusText}`;
      try {
        const payload = await response.json();
        if (payload && payload.error) message = payload.error;
      } catch {
        /* ignore */
      }
      throw new Error(message);
    }
    if (response.status === 204) return null;
    return response.json();
  }

  async function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return;
    }
    // Umbrel serves the panel over plain HTTP on the LAN, where the async
    // clipboard API is unavailable. Fall back to a temporary textarea.
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    const copied = document.execCommand("copy");
    document.body.removeChild(area);
    if (!copied) throw new Error("copy failed");
  }

  function toast(message, kind = "") {
    const element = $("#toast");
    element.textContent = message;
    element.className = `toast show ${kind}`;
    clearTimeout(toast.timer);
    toast.timer = setTimeout(() => {
      element.className = "toast";
    }, 4200);
  }

  function setStatus(kind, text) {
    const pill = $("#status-pill");
    pill.className = `pill ${kind}`;
    pill.textContent = text;
  }

  function scheduleRefresh() {
    if (state.refreshTimer) return;
    state.refreshTimer = setTimeout(() => {
      state.refreshTimer = null;
      loadState();
    }, 120);
  }

  async function loadState() {
    if (state.loading) return;
    state.loading = true;
    try {
      const data = await api("/api/state");
      state.data = data;
      state.peers = data.peers || [];
      state.transfers = data.transfers || [];
      state.pending = data.pending || [];
      if (
        state.selectedPeer &&
        !state.peers.some((peer) => peer.fingerprint === state.selectedPeer)
      ) {
        state.selectedPeer = null;
      }
      render();
      setStatus("pill-ok", "En línea");
    } catch (error) {
      setStatus("pill-error", "Sin conexión");
      if (state.view === "receive") {
        $("#receive-status").innerHTML = `<div class="empty-state">No se pudo conectar con el backend: ${esc(error.message)}</div>`;
      }
    } finally {
      state.loading = false;
    }
  }

  function connectEvents() {
    const source = new EventSource("/api/events");
    source.onopen = () => setStatus("pill-ok", "En línea");
    source.onerror = () => setStatus("pill-wait", "Reconectando…");
    source.onmessage = (event) => {
      try {
        const payload = JSON.parse(event.data);
        if (payload.kind === "error" && payload.data && payload.data.message) {
          toast(payload.data.message, "error");
        }
        scheduleRefresh();
      } catch {
        scheduleRefresh();
      }
    };
  }

  function openView(view) {
    state.view = view;
    $$(".nav-item").forEach((button) => {
      button.classList.toggle("active", button.dataset.view === view);
    });
    $$(".view").forEach((section) => {
      section.classList.toggle("active", section.id === `view-${view}`);
    });
    const [title, subtitle] = viewMeta[view] || viewMeta.send;
    $("#view-title").textContent = title;
    $("#view-subtitle").textContent = subtitle;
    if (view === "files") loadFiles();
    if (view === "settings") {
      state.settingsDirty = false;
      fillSettings();
    }
  }

  function deviceIcon(type) {
    const common = 'fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"';
    switch (type) {
      case "Mobile":
        return `<svg viewBox="0 0 24 24" ${common}><rect x="7" y="2.5" width="10" height="19" rx="2.2"/><path d="M11 18.5h2"/></svg>`;
      case "Desktop":
        return `<svg viewBox="0 0 24 24" ${common}><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>`;
      case "Web":
        return `<svg viewBox="0 0 24 24" ${common}><circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.3 2.3 3.4 5.2 3.4 8.5s-1.1 6.2-3.4 8.5c-2.3-2.3-3.4-5.2-3.4-8.5S9.7 5.8 12 3.5Z"/></svg>`;
      case "Server":
      case "Headless":
        return `<svg viewBox="0 0 24 24" ${common}><rect x="4" y="3.5" width="16" height="7" rx="1.5"/><rect x="4" y="13.5" width="16" height="7" rx="1.5"/><path d="M8 7h.01M8 17h.01"/></svg>`;
      default:
        return `<svg viewBox="0 0 24 24" ${common}><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>`;
    }
  }

  function render() {
    if (!state.data) return;
    const identity = state.data.identity || {};
    const settings = state.data.settings || {};

    $("#side-alias").textContent = identity.alias || "Umbrel";
    $("#side-fingerprint").textContent = identity.fingerprint
      ? `${identity.fingerprint.slice(0, 16)}…`
      : "—";
    $("#pending-badge").classList.toggle("hidden", state.pending.length === 0);
    $("#pending-badge").textContent = String(state.pending.length);
    $("#destination-code").textContent = settings.destination || "/data/received";
    renderLegacyNote();

    renderPeers();
    renderStatusCards();
    renderPending();
    renderTransfers();
    renderSettings();
    if (state.view === "files") renderFiles();
    updateSendButton();
  }

  function renderLegacyNote() {
    const note = $("#legacy-note");
    if (!note) return;
    const meta = state.filesMeta;
    if (meta && meta.legacyDestination && meta.legacyFiles > 0) {
      note.textContent =
        `Hay ${meta.legacyFiles} fichero(s) antiguos en ${meta.legacyDestination}. ` +
        "Siguen ahí y no se han movido; cambia temporalmente la carpeta de recepción para verlos.";
      note.classList.remove("hidden");
    } else {
      note.classList.add("hidden");
    }
  }

  function renderPeers() {
    const container = $("#peers");
    if (!state.peers.length) {
      container.innerHTML = `<div class="empty-state">No hay dispositivos todavía. Abre LocalSend en tu móvil o PC, o añade uno por IP.</div>`;
      return;
    }
    container.innerHTML = state.peers
      .map((peer) => {
        const selected = peer.fingerprint === state.selectedPeer ? " selected" : "";
        const unconfirmed = peer.confirmed ? "" : " unconfirmed";
        const detail = [peer.deviceModel, `${peer.ip}:${peer.port}`]
          .filter(Boolean)
          .join(" · ");
        return `<button class="peer-card${selected}${unconfirmed}" data-fingerprint="${esc(peer.fingerprint)}">
          <span class="peer-icon">${deviceIcon(peer.deviceType)}</span>
          <span class="peer-meta">
            <strong>${esc(peer.alias)}</strong>
            <span>${esc(detail)}</span>
          </span>
        </button>`;
      })
      .join("");

    $$(".peer-card").forEach((card) => {
      card.addEventListener("click", () => {
        const peer = state.peers.find((item) => item.fingerprint === card.dataset.fingerprint);
        if (!peer) return;
        if (!peer.confirmed) {
          toast("Ese dispositivo no está verificado todavía", "error");
          return;
        }
        state.selectedPeer =
          state.selectedPeer === peer.fingerprint ? null : peer.fingerprint;
        renderPeers();
        updateSendButton();
      });
    });
  }

  function renderStatusCards() {
    const container = $("#receive-status");
    const data = state.data;
    if (!data) return;
    const identity = data.identity || {};
    const settings = data.settings || {};
    const health = data.health || {};
    const listening = data.serverListening !== false;
    const addresses = (identity.addresses || [])
      .map((address) => `<span>${esc(address)}</span>`)
      .join("");
    container.innerHTML = `
      <div class="stat">
        <div class="label">Estado</div>
        <div class="value" style="color:${listening ? "var(--ok)" : "var(--danger)"}">
          ${listening ? "Receptor activo" : "Receptor detenido"}
        </div>
        <div class="value mono">${esc(identity.alias || "Umbrel")}</div>
      </div>
      <div class="stat">
        <div class="label">Direcciones</div>
        <div class="address-list">${addresses || "<span>—</span>"}</div>
      </div>
      <div class="stat">
        <div class="label">PIN para recibir</div>
        <div class="value">${settings.pinSet ? esc(settings.pin) : "Sin PIN"}</div>
      </div>
      <div class="stat">
        <div class="label">Quick Save</div>
        <div class="value">${esc(quickSaveLabels[settings.quickSave] || settings.quickSave || "—")}</div>
      </div>
      <div class="stat">
        <div class="label">Fingerprint</div>
        <div class="value mono">${esc(identity.fingerprint || "—")}</div>
      </div>
      <div class="stat">
        <div class="label">Versión</div>
        <div class="value">${esc((data.app && data.app.version) || "—")}</div>
      </div>`;
  }

  function renderPending() {
    const container = $("#pending-list");
    if (!state.pending.length) {
      container.innerHTML = `<div class="empty-inline">No hay solicitudes pendientes.</div>`;
      return;
    }
    container.innerHTML = state.pending
      .map((pending) => {
        const files = (pending.files || [])
          .map((file) => `<li>${esc(file.name)} · ${formatBytes(file.size)}</li>`)
          .join("");
        const message = pending.message
          ? `<div class="transfer-message"><pre>${esc(pending.message)}</pre></div>`
          : "";
        return `<div class="pending" data-id="${esc(pending.id)}">
          <div class="pending-head">
            <div>
              <strong>${esc(pending.alias)}</strong>
              <div class="transfer-sub">${esc(pending.ip)} · ${formatBytes(pending.totalBytes)}</div>
            </div>
            <span class="transfer-status">Pendiente</span>
          </div>
          ${message}
          ${pending.message ? "" : `<ul class="pending-files">${files}</ul>`}
          <div class="pending-actions">
            <button class="primary-button" data-action="accept">Aceptar</button>
            <button class="ghost-button" data-action="decline">Rechazar</button>
          </div>
        </div>`;
      })
      .join("");

    $$(".pending").forEach((card) => {
      card.querySelectorAll("[data-action]").forEach((button) => {
        button.addEventListener("click", async () => {
          const id = card.dataset.id;
          const action = button.dataset.action;
          button.disabled = true;
          try {
            await api(`/api/pending/${encodeURIComponent(id)}/${action}`, { method: "POST" });
            toast(action === "accept" ? "Transferencia aceptada" : "Transferencia rechazada", "ok");
            await loadState();
          } catch (error) {
            toast(error.message, "error");
            button.disabled = false;
          }
        });
      });
    });
  }

  function renderTransfers() {
    renderTransferList(
      $("#send-transfers"),
      state.transfers.filter((transfer) => transfer.direction === "send"),
      "Sin envíos todavía."
    );
    renderTransferList(
      $("#receive-transfers"),
      state.transfers.filter((transfer) => transfer.direction === "receive"),
      "Sin recepciones todavía."
    );
    updateHistoryButtons();
  }

  function updateHistoryButtons() {
    const finished = state.transfers.filter(
      (transfer) => !["preparing", "sending", "receiving"].includes(transfer.status)
    );
    const sendButton = $("#clear-send-history");
    const receiveButton = $("#clear-receive-history");
    if (sendButton) {
      sendButton.disabled = !finished.some((transfer) => transfer.direction === "send");
    }
    if (receiveButton) {
      receiveButton.disabled = !finished.some((transfer) => transfer.direction === "receive");
    }
  }

  function renderTransferList(container, transfers, emptyText) {
    if (!container) return;
    if (!transfers.length) {
      container.innerHTML = `<div class="empty-inline">${esc(emptyText)}</div>`;
      return;
    }
    container.innerHTML = transfers
      .map((transfer) => {
        const percent = transfer.totalBytes
          ? Math.min(100, Math.round((transfer.doneBytes / transfer.totalBytes) * 100))
          : 0;
        const message = transfer.message
          ? `<div class="transfer-message">
              <pre>${esc(transfer.message)}</pre>
              <button class="link-button" data-copy-message="${esc(transfer.id)}">Copiar</button>
            </div>`
          : "";
        const files = transfer.message
          ? ""
          : (transfer.files || [])
              .slice(0, 6)
              .map((file) => `<li><span>${esc(file.name)}</span><span>${formatBytes(file.size)}</span></li>`)
              .join("");
        const more =
          !transfer.message && transfer.files && transfer.files.length > 6
            ? `<li><span>… y ${transfer.files.length - 6} más</span><span></span></li>`
            : "";
        const status = transfer.status || "pending";
        const active = ["sending", "receiving", "preparing"].includes(status);
        const cancel =
          transfer.direction === "send" && active
            ? `<button class="ghost-button" data-cancel="${esc(transfer.id)}">Cancelar</button>`
            : "";
        const remove = !active
          ? `<button class="ghost-button" data-delete="${esc(transfer.id)}">Borrar registro</button>`
          : "";
        return `<div class="transfer">
          <div class="transfer-head">
            <div>
              <div class="transfer-title">${esc(transfer.peerAlias || "Dispositivo")}</div>
              <div class="transfer-sub">${formatDate(transfer.startedAt)} · ${formatBytes(transfer.totalBytes)}</div>
            </div>
            <span class="transfer-status ${esc(status)}">${esc(statusLabels[status] || status)}</span>
          </div>
          ${message}
          ${transfer.message ? "" : `<div class="progress"><div class="progress-bar" style="width:${percent}%"></div></div>`}
          ${transfer.message ? "" : `<ul class="transfer-files">${files}${more}</ul>`}
          ${transfer.error ? `<p class="hint" style="color:var(--danger)">${esc(transfer.error)}</p>` : ""}
          <div class="transfer-actions">${cancel}${remove}</div>
        </div>`;
      })
      .join("");

    container.querySelectorAll("[data-cancel]").forEach((button) => {
      button.addEventListener("click", async () => {
        button.disabled = true;
        try {
          await api(`/api/transfers/${encodeURIComponent(button.dataset.cancel)}/cancel`, {
            method: "POST",
          });
        } catch (error) {
          toast(error.message, "error");
          button.disabled = false;
        }
      });
    });

    container.querySelectorAll("[data-delete]").forEach((button) => {
      button.addEventListener("click", async () => {
        button.disabled = true;
        try {
          await api(`/api/transfers/${encodeURIComponent(button.dataset.delete)}`, {
            method: "DELETE",
          });
          toast("Registro borrado (el fichero no se toca)", "ok");
          await loadState();
        } catch (error) {
          toast(error.message, "error");
          button.disabled = false;
        }
      });
    });

    container.querySelectorAll("[data-copy-message]").forEach((button) => {
      button.addEventListener("click", async () => {
        const transfer = transfers.find((item) => item.id === button.dataset.copyMessage);
        if (!transfer || !transfer.message) return;
        try {
          await copyText(transfer.message);
          toast("Mensaje copiado", "ok");
        } catch {
          toast("No se pudo copiar el mensaje", "error");
        }
      });
    });
  }

  async function loadFiles() {
    try {
      const data = await api("/api/files");
      state.files = data.files || [];
      state.filesMeta = data;
      $("#destination-code").textContent = data.destination || state.data?.settings?.destination || "/data/received";
      renderLegacyNote();
      renderFiles();
    } catch (error) {
      $("#files-list").innerHTML = `<div class="empty-state">${esc(error.message)}</div>`;
    }
  }

  function renderFiles() {
    const container = $("#files-list");
    if (!container) return;
    if (!state.files.length) {
      container.innerHTML = `<div class="empty-inline">Todavía no has recibido ficheros.</div>`;
      return;
    }
    container.innerHTML = state.files
      .map(
        (file) => `<div class="file-row">
          <div class="file-icon">▤</div>
          <div class="file-meta">
            <strong>${esc(file.name)}</strong>
            <span>${formatBytes(file.size)} · ${formatDate(file.modified)}</span>
          </div>
          <a class="file-download" href="/api/files/download?path=${encodeURIComponent(file.path)}">Descargar</a>
        </div>`
      )
      .join("");
  }

  function fillSettings() {
    if (!state.data) return;
    const settings = state.data.settings || {};
    $("#settings-alias").value = settings.alias || "";
    $("#settings-pin").value = settings.pin || "";
    $("#settings-send-pin").value = settings.sendPin || "";
    $("#settings-quick-save").value = settings.quickSave || "all";
    $("#settings-destination").value = settings.destination || "/data/received";
    $("#settings-history-retention").value = String(settings.historyRetentionDays ?? 7);
    const warning = $("#settings-storage-warning");
    warning.textContent = settings.storageWarning || "";
    warning.classList.toggle("hidden", !settings.storageWarning);
    $("#about-version").textContent = (state.data.app && state.data.app.version) || "—";
    state.settingsDirty = false;
  }

  function renderSettings() {
    if (state.view !== "settings") return;
    if (!state.settingsDirty) fillSettings();
  }

  function updateSendButton() {
    const button = $("#send-button");
    const ready = Boolean(state.selectedPeer) && state.pickedFiles.length > 0;
    button.disabled = !ready;
    const count = state.pickedFiles.length;
    button.textContent = count > 1 ? `Enviar ${count} ficheros` : "Enviar";

    const messageButton = $("#send-message-button");
    const text = $("#message-text").value.trim();
    messageButton.disabled = !(state.selectedPeer && text);
  }

  function renderPicked() {
    const container = $("#picked-files");
    if (!state.pickedFiles.length) {
      container.innerHTML = "";
      updateSendButton();
      return;
    }
    container.innerHTML = state.pickedFiles
      .map(
        (file, index) => `<div class="picked-file">
          <span>${esc(file.name)}</span>
          <span>${formatBytes(file.size)} <button class="link-button" data-remove="${index}">quitar</button></span>
        </div>`
      )
      .join("");
    container.querySelectorAll("[data-remove]").forEach((button) => {
      button.addEventListener("click", () => {
        state.pickedFiles.splice(Number(button.dataset.remove), 1);
        renderPicked();
      });
    });
    updateSendButton();
  }

  function addPickedFiles(fileList) {
    const existing = new Set(
      state.pickedFiles.map((file) => `${file.name}:${file.size}`)
    );
    for (const file of Array.from(fileList || [])) {
      const key = `${file.name}:${file.size}`;
      if (!existing.has(key)) {
        state.pickedFiles.push(file);
        existing.add(key);
      }
    }
    renderPicked();
  }

  function sendFiles() {
    if (!state.selectedPeer || !state.pickedFiles.length) return;
    const peer = state.peers.find((item) => item.fingerprint === state.selectedPeer);
    if (!peer) return;

    const form = new FormData();
    form.append("peer", peer.fingerprint);
    const pin = $("#send-pin").value.trim();
    if (pin) form.append("pin", pin);
    for (const file of state.pickedFiles) form.append("files", file, file.name);

    const progress = $("#upload-progress");
    const bar = $("#upload-bar");
    progress.classList.remove("hidden");
    bar.style.width = "0%";
    $("#send-button").disabled = true;

    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/send");
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable) {
        bar.style.width = `${Math.round((event.loaded / event.total) * 100)}%`;
      }
    };
    xhr.onload = async () => {
      progress.classList.add("hidden");
      $("#send-button").disabled = false;
      if (xhr.status >= 200 && xhr.status < 300) {
        toast(`Enviando a ${peer.alias}…`, "ok");
        state.pickedFiles = [];
        $("#file-input").value = "";
        renderPicked();
        await loadState();
      } else {
        let message = `Error ${xhr.status}`;
        try {
          const payload = JSON.parse(xhr.responseText);
          if (payload.error) message = payload.error;
        } catch {
          /* ignore */
        }
        toast(message, "error");
      }
    };
    xhr.onerror = () => {
      progress.classList.add("hidden");
      $("#send-button").disabled = false;
      toast("No se pudo subir el fichero", "error");
    };
    xhr.send(form);
  }

  async function sendMessage() {
    if (!state.selectedPeer) return;
    const peer = state.peers.find((item) => item.fingerprint === state.selectedPeer);
    const text = $("#message-text").value;
    if (!peer || !text.trim()) return;

    const bytes = new TextEncoder().encode(text).length;
    if (bytes > 16 * 1024) {
      toast("El mensaje supera 16 KB: se enviará como fichero .txt", "ok");
    }

    const form = new FormData();
    form.append("peer", peer.fingerprint);
    const pin = $("#send-pin").value.trim();
    if (pin) form.append("pin", pin);
    form.append("text", text);

    const button = $("#send-message-button");
    button.disabled = true;
    try {
      await api("/api/send", { method: "POST", body: form });
      toast(`Mensaje enviado a ${peer.alias}`, "ok");
      $("#message-text").value = "";
      updateSendButton();
      await loadState();
    } catch (error) {
      toast(error.message, "error");
      button.disabled = false;
    }
  }

  async function saveSettings() {
    const body = {
      alias: $("#settings-alias").value.trim(),
      pin: $("#settings-pin").value.trim(),
      sendPin: $("#settings-send-pin").value.trim(),
      quickSave: $("#settings-quick-save").value,
      destination: $("#settings-destination").value.trim(),
      historyRetentionDays: Number($("#settings-history-retention").value),
    };
    const button = $("#settings-save");
    button.disabled = true;
    try {
      const result = await api("/api/settings", {
        method: "PUT",
        body: JSON.stringify(body),
      });
      state.settingsDirty = false;
      if (result.restartRequired) {
        toast("Guardado. Reiniciando el receptor…", "ok");
        await waitForRestart();
        window.location.reload();
      } else {
        toast("Ajustes guardados", "ok");
        await loadState();
      }
    } catch (error) {
      toast(error.message, "error");
    } finally {
      button.disabled = false;
    }
  }

  async function waitForRestart() {
    for (let attempt = 0; attempt < 30; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 1000));
      try {
        const response = await fetch("/api/health", { cache: "no-store" });
        if (response.ok) return;
      } catch {
        /* still restarting */
      }
    }
  }

  function bindEvents() {
    $$(".nav-item").forEach((button) => {
      button.addEventListener("click", () => openView(button.dataset.view));
    });

    $("#refresh-button").addEventListener("click", () => {
      loadState();
      if (state.view === "files") loadFiles();
    });

    $("#add-peer-toggle").addEventListener("click", () => {
      $("#add-peer-form").classList.toggle("hidden");
    });
    $("#peer-cancel-button").addEventListener("click", () => {
      $("#add-peer-form").classList.add("hidden");
    });
    $("#peer-add-button").addEventListener("click", async () => {
      const ip = $("#peer-ip").value.trim();
      if (!ip) {
        toast("Introduce una IP", "error");
        return;
      }
      const portValue = $("#peer-port").value.trim();
      const payload = { ip };
      if (portValue) payload.port = Number(portValue);
      const button = $("#peer-add-button");
      button.disabled = true;
      try {
        await api("/api/peers", { method: "POST", body: JSON.stringify(payload) });
        toast("Dispositivo añadido", "ok");
        $("#peer-ip").value = "";
        $("#peer-port").value = "";
        $("#add-peer-form").classList.add("hidden");
        await loadState();
      } catch (error) {
        toast(error.message, "error");
      } finally {
        button.disabled = false;
      }
    });

    $("#pick-files").addEventListener("click", () => $("#file-input").click());
    $("#file-input").addEventListener("change", (event) => {
      addPickedFiles(event.target.files);
      event.target.value = "";
    });

    const dropzone = $("#dropzone");
    dropzone.addEventListener("dragover", (event) => {
      event.preventDefault();
      dropzone.classList.add("drag");
    });
    dropzone.addEventListener("dragleave", () => dropzone.classList.remove("drag"));
    dropzone.addEventListener("drop", (event) => {
      event.preventDefault();
      dropzone.classList.remove("drag");
      addPickedFiles(event.dataTransfer.files);
    });

    $("#send-button").addEventListener("click", sendFiles);
    $("#message-text").addEventListener("input", updateSendButton);
    $("#send-message-button").addEventListener("click", sendMessage);
    $("#settings-save").addEventListener("click", saveSettings);
    $("#files-refresh").addEventListener("click", loadFiles);

    $("#clear-send-history").addEventListener("click", () => clearHistory("send"));
    $("#clear-receive-history").addEventListener("click", () => clearHistory("receive"));

    $("#random-alias").addEventListener("click", async () => {
      try {
        const result = await api("/api/settings/alias/random", { method: "POST" });
        $("#settings-alias").value = result.alias || "";
        state.settingsDirty = true;
        toast("Alias aleatorio generado. Pulsa Guardar para aplicarlo.", "ok");
      } catch (error) {
        toast(error.message, "error");
      }
    });

    $$("[data-destination]").forEach((button) => {
      button.addEventListener("click", () => {
        $("#settings-destination").value = button.dataset.destination;
        state.settingsDirty = true;
      });
    });

    $("#copy-destination").addEventListener("click", async () => {
      const destination = $("#destination-code").textContent || "/data/received";
      try {
        await copyText(destination);
        toast("Ruta copiada", "ok");
      } catch {
        toast("No se pudo copiar la ruta", "error");
      }
    });

    [
      "settings-alias",
      "settings-pin",
      "settings-send-pin",
      "settings-quick-save",
      "settings-destination",
      "settings-history-retention",
    ].forEach((id) => {
      $(`#${id}`).addEventListener("input", () => {
        state.settingsDirty = true;
      });
      $(`#${id}`).addEventListener("change", () => {
        state.settingsDirty = true;
      });
    });
  }

  async function clearHistory(direction) {
    const label = direction === "send" ? "envíos" : "recepciones";
    if (!window.confirm(`¿Vaciar el registro de ${label}? Los ficheros no se borran.`)) {
      return;
    }
    try {
      const result = await api(`/api/transfers?direction=${direction}`, { method: "DELETE" });
      toast(`${result.removed} registro(s) borrados`, "ok");
      await loadState();
    } catch (error) {
      toast(error.message, "error");
    }
  }

  async function boot() {
    bindEvents();
    await loadState();
    connectEvents();
    setInterval(loadState, 10000);
    setInterval(() => {
      if (state.view === "files") loadFiles();
    }, 15000);
  }

  boot();
})();
