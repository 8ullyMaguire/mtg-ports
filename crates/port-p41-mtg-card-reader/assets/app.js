// P41 clean-room card reader browser UI: camera capture, upload, client-side
// crop/canvas upload, upstream-compatible /identify_card calls, collection and
// deck-list controls. No external JS build/runtime or CDN dependency.

(function () {
  "use strict";

  var camWorking = false;
  var currentStream = null;
  var currentCardSfid = null;
  var currentCardId = null;
  var currentBoard = "main";
  var uploadedImage = null;
  var uploadedName = "";

  function $(id) { return document.getElementById(id); }

  function setStatus(msg) {
    var el = $("cameraStatus");
    if (el) el.textContent = msg;
  }

  function setScanStatus(msg) {
    var el = $("scanStatus");
    if (el) el.textContent = msg;
  }

  function setCardButtons(enabled) {
    ["add1", "add4", "add10", "rem1", "rem4", "rem10", "remall"].forEach(function (id) {
      var b = $(id);
      if (b) b.disabled = !enabled;
    });
  }

  function updateIdentifyButton() {
    var btn = $("identifyButton");
    if (!btn) return;
    btn.disabled = !(camWorking || uploadedImage);
  }

  // --- Camera enumeration and capture (getUserMedia) ----------------------
  async function listCameras() {
    var select = $("cameraSelect");
    if (!select) return;
    if (!navigator.mediaDevices || !navigator.mediaDevices.enumerateDevices) {
      setStatus("Camera API unavailable in this browser; use image upload.");
      return;
    }
    try {
      var devices = await navigator.mediaDevices.enumerateDevices();
      var current = select.value;
      select.innerHTML = "";
      var count = 0;
      devices.forEach(function (d) {
        if (d.kind !== "videoinput") return;
        count += 1;
        var opt = document.createElement("option");
        opt.value = d.deviceId || "";
        opt.textContent = d.label || ("camera " + count);
        select.appendChild(opt);
      });
      if (count === 0) {
        var none = document.createElement("option");
        none.value = "";
        none.textContent = "No camera detected";
        select.appendChild(none);
      }
      if (current) select.value = current;
    } catch (err) {
      setStatus("Camera enumeration failed: " + err);
    }
  }

  async function startCamera() {
    var video = $("webcamFeed");
    if (!video) return;
    if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
      setStatus("getUserMedia unavailable; use image upload instead.");
      camWorking = false;
      updateIdentifyButton();
      return;
    }
    if (currentStream) {
      currentStream.getTracks().forEach(function (t) { t.stop(); });
      currentStream = null;
    }
    var select = $("cameraSelect");
    var deviceId = select ? select.value : "";
    var constraints = { video: deviceId ? { deviceId: { exact: deviceId } } : true };
    try {
      currentStream = await navigator.mediaDevices.getUserMedia(constraints);
      video.srcObject = currentStream;
      camWorking = true;
      setStatus("Camera connected. Place a card in frame or upload an image.");
      listCameras();
    } catch (err) {
      camWorking = false;
      setStatus("Camera error: " + err + ". Upload a card image instead.");
    }
    updateIdentifyButton();
  }

  // --- Upload + client-side crop/upload -----------------------------------
  function loadUploadedFile(file) {
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onload = function () {
        var img = new Image();
        img.onload = function () {
          uploadedImage = img;
          uploadedName = file.name || "upload";
          setStatus("Loaded " + uploadedName + " (" + img.width + "x" + img.height + "); press Identify Card.");
          updateIdentifyButton();
          resolve(img);
        };
        img.onerror = function () { reject(new Error("invalid image file")); };
        img.src = reader.result;
      };
      reader.onerror = function () { reject(new Error("could not read file")); };
      reader.readAsDataURL(file);
    });
  }

  // Client-side crop: draw source (upload or camera frame) into a canvas and
  // crop using cropX/cropY/cropW/cropH, then encode PNG data URI for upload.
  function captureAndCropDataUrl() {
    var cropCanvas = $("cropCanvas");
    if (!cropCanvas) {
      cropCanvas = document.createElement("canvas");
      cropCanvas.id = "cropCanvas";
      cropCanvas.hidden = true;
      document.body.appendChild(cropCanvas);
    }
    var source = null;
    var sw = 0, sh = 0;
    var video = $("webcamFeed");
    if (uploadedImage) {
      source = uploadedImage;
      sw = uploadedImage.naturalWidth || uploadedImage.width;
      sh = uploadedImage.naturalHeight || uploadedImage.height;
    } else if (camWorking && video && video.videoWidth) {
      source = video;
      sw = video.videoWidth;
      sh = video.videoHeight;
    } else {
      return null;
    }
    var x = parseInt(($("cropX") || {}).value || "0", 10) || 0;
    var y = parseInt(($("cropY") || {}).value || "0", 10) || 0;
    var w = parseInt(($("cropW") || {}).value || "0", 10) || 0;
    var h = parseInt(($("cropH") || {}).value || "0", 10) || 0;
    if (w <= 0 || h <= 0) { x = 0; y = 0; w = sw; h = sh; }
    x = Math.max(0, Math.min(sw - 1, x));
    y = Math.max(0, Math.min(sh - 1, y));
    w = Math.min(w, sw - x);
    h = Math.min(h, sh - y);
    cropCanvas.width = w;
    cropCanvas.height = h;
    var ctx = cropCanvas.getContext("2d");
    ctx.drawImage(source, x, y, w, h, 0, 0, w, h);
    return cropCanvas.toDataURL("image/png");
  }

  async function refreshLatestScanLink() {
    try {
      var res = await fetch("/api/scans?limit=1");
      var data = await res.json();
      var latest = (data.scans || [])[0];
      if (latest) {
        var link = $("resultLink");
        if (link) {
          link.href = "/scan/" + latest.id;
          link.textContent = "Open scan #" + latest.id + " result & preview";
        }
        var preview = $("cardImage");
        if (preview && latest.has_image) {
          preview.src = "/api/scans/" + latest.id + "/image";
        }
      }
    } catch (err) { /* history link is optional */ }
  }

  async function identifyCard() {
    var dataUrl = captureAndCropDataUrl();
    if (!dataUrl) {
      setScanStatus("Choose an image file or start the camera first.");
      return;
    }
    setCardButtons(false);
    setScanStatus("Identifying card…");
    var fd = new FormData();
    fd.append("image", dataUrl);
    var setcode = $("setcode") ? $("setcode").value : "";
    fd.append("setcode", setcode);
    try {
      var res = await fetch("/identify_card", { method: "POST", body: fd });
      if (res.ok) {
        var sfid = (await res.text()).trim();
        currentCardSfid = sfid;
        var detailRes = await fetch("/api/cards/" + encodeURIComponent(sfid));
        var card = detailRes.ok ? await detailRes.json() : { name: sfid, sfid: sfid };
        currentCardId = card.id || null;
        var nameEl = $("cardName");
        if (nameEl) nameEl.textContent = card.name || sfid;
        var linkEl = $("cardLink");
        if (linkEl) {
          linkEl.innerHTML = '<a href="/api/cards/' + encodeURIComponent(sfid) + '">API card detail</a>';
        }
        if (card.image_url) {
          var img = $("cardImage");
          if (img) img.src = card.image_url;
        }
        setCardButtons(true);
        setScanStatus("Identified: " + (card.name || sfid) + " (" + sfid + ")");
        refreshLatestScanLink();
      } else {
        var text = (await res.text()).trim();
        currentCardSfid = null;
        currentCardId = null;
        setCardButtons(false);
        var nameEl2 = $("cardName");
        if (nameEl2) nameEl2.innerHTML = "&nbsp;";
        var linkEl2 = $("cardLink");
        if (linkEl2) linkEl2.innerHTML = "&nbsp;";
        var imgEl2 = $("cardImage");
        if (imgEl2) imgEl2.src = "/assets/cardback.svg";
        setScanStatus(text || "No card match found.");
      }
    } catch (err) {
      setScanStatus("Identify request failed: " + err);
    }
  }

  // --- Collection add/remove/save/clear -----------------------------------
  async function collectionRequest(path, body) {
    try {
      var res = await fetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body)
      });
      var data = await res.json();
      var out = $("opResult");
      if (out) out.textContent = JSON.stringify(data, null, 2);
      if (res.ok) {
        var list = $("cardList");
        if (list && typeof data.decklist_text === "string") list.value = data.decklist_text;
      } else {
        setScanStatus("Collection error: " + (data.message || data.error));
      }
    } catch (err) {
      setScanStatus("Collection request failed: " + err);
    }
  }

  function addCopies(n) {
    if (!currentCardSfid) return;
    collectionRequest("/api/collection/add", {
      card: currentCardSfid,
      quantity: n,
      board: currentBoard
    });
  }

  function removeCopies(n, all) {
    if (!currentCardSfid) return;
    collectionRequest("/api/collection/remove", {
      card: currentCardSfid,
      quantity: all ? null : n,
      all: !!all,
      board: currentBoard
    });
  }

  async function clearCollection() {
    if (window.confirm && !window.confirm("Are you sure you want to clear the card list?")) return;
    await collectionRequest("/api/collection/clear", {});
  }

  function saveDecklist() {
    var list = $("cardList");
    var text = list ? list.value : "";
    var blob = new Blob([text], { type: "text/plain;charset=utf-8" });
    var a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = "decklist.txt";
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(a.href);
  }

  // --- Info modal (upstream-style Information dialog) --------------------
  function openInfo() {
    var modal = $("infoModal");
    if (!modal) return;
    if (typeof modal.showModal === "function") {
      if (!modal.open) modal.showModal();
    } else {
      modal.setAttribute("open", "");
    }
  }

  function closeInfo() {
    var modal = $("infoModal");
    if (!modal) return;
    if (typeof modal.close === "function") {
      if (modal.open) modal.close();
    } else {
      modal.removeAttribute("open");
    }
  }

  // --- Notification banner (Test Notification control) --------------------
  var notifTimer = null;

  function hideNotification() {
    var notif = $("notification");
    if (!notif) return;
    notif.hidden = true;
    if (notifTimer) {
      clearTimeout(notifTimer);
      notifTimer = null;
    }
  }

  function showNotification(message) {
    var notif = $("notification");
    var text = $("notificationText");
    if (!notif || !text) return;
    text.textContent = message;
    notif.hidden = false;
    if (notifTimer) clearTimeout(notifTimer);
    notifTimer = setTimeout(hideNotification, 6000);
  }

  document.addEventListener("DOMContentLoaded", function () {
    var identifyBtn = $("identifyButton");
    if (identifyBtn) identifyBtn.addEventListener("click", identifyCard);
    var reloadBtn = $("reloadCamButton");
    if (reloadBtn) reloadBtn.addEventListener("click", startCamera);
    var camSelect = $("cameraSelect");
    if (camSelect) camSelect.addEventListener("change", startCamera);
    var captureBtn = $("captureCropButton");
    if (captureBtn) {
      captureBtn.addEventListener("click", function () {
        if (captureAndCropDataUrl()) {
          setStatus("Captured/cropped frame in client canvas; press Identify Card.");
        } else {
          setStatus("No camera frame or uploaded image to crop yet.");
        }
      });
    }
    var fileInput = $("imageFile");
    if (fileInput) {
      fileInput.addEventListener("change", function () {
        var f = fileInput.files && fileInput.files[0];
        if (f) loadUploadedFile(f).catch(function (e) { setStatus("Upload error: " + e.message); });
      });
    }
    var bindings = [["add1", function () { addCopies(1); }],
                    ["add4", function () { addCopies(4); }],
                    ["add10", function () { addCopies(10); }],
                    ["rem1", function () { removeCopies(1, false); }],
                    ["rem4", function () { removeCopies(4, false); }],
                    ["rem10", function () { removeCopies(10, false); }],
                    ["remall", function () { removeCopies(0, true); }]];
    bindings.forEach(function (pair) {
      var el = $(pair[0]);
      if (el) el.addEventListener("click", pair[1]);
    });
    var sideboardBtn = $("sideboardButton");
    if (sideboardBtn) {
      sideboardBtn.addEventListener("click", function () {
        currentBoard = currentBoard === "main" ? "sideboard" : "main";
        sideboardBtn.textContent = currentBoard === "main" ? "Start Sideboard" : "Back to Main Deck";
        var list = $("cardList");
        if (list && currentBoard === "sideboard" && list.value.indexOf("Sideboard:") === -1) {
          list.value = list.value + "\n\nSideboard:";
        }
      });
    }
    var saveBtn = $("saveButton");
    if (saveBtn) saveBtn.addEventListener("click", saveDecklist);
    var clearBtn = $("clearButton");
    if (clearBtn) clearBtn.addEventListener("click", clearCollection);

    document.querySelectorAll(".open-modal").forEach(function (btn) {
      btn.addEventListener("click", openInfo);
    });
    document.querySelectorAll(".close-modal").forEach(function (btn) {
      btn.addEventListener("click", closeInfo);
    });
    var infoModal = $("infoModal");
    if (infoModal) {
      infoModal.addEventListener("click", function (ev) {
        if (ev.target === infoModal) closeInfo();
      });
    }
    document.addEventListener("keydown", function (ev) {
      if (ev.key === "Escape") closeInfo();
    });

    var testNotifBtn = $("testNotification");
    if (testNotifBtn) {
      testNotifBtn.addEventListener("click", function () {
        showNotification("Test notification: identified cards and deck-list changes are reported here.");
      });
    }
    var closeNotifBtn = $("closeNotification");
    if (closeNotifBtn) closeNotifBtn.addEventListener("click", hideNotification);

    listCameras();
    startCamera();
  });
})();
