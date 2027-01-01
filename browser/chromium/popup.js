const button = document.getElementById("toggle");
const status = document.getElementById("status");
const requested = {permissions: ["downloads"]};
let enabled = false;

function render() {
  chrome.permissions.contains(requested, (granted) => {
    if (chrome.runtime.lastError) {
      status.textContent = "Impossible de lire l’autorisation.";
      return;
    }
    enabled = granted;
    button.textContent = enabled ? "Désactiver les propositions automatiques" : "Activer les propositions automatiques";
    status.textContent = enabled ? "Actif pour les nouveaux téléchargements compatibles." : "Désactivé. Le menu contextuel reste disponible.";
    button.disabled = false;
  });
}

button.addEventListener("click", () => {
  button.disabled = true;
  // Request is initiated directly by this user gesture.
  const change = enabled ? chrome.permissions.remove : chrome.permissions.request;
  change.call(chrome.permissions, requested, () => {
    const error = chrome.runtime.lastError;
    render();
    if (error) status.textContent = "Autorisation non modifiée.";
  });
});
render();
