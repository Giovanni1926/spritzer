// Pulsante «Copia» del comando di installazione. Nessuna dipendenza, nessuna rete.
document.querySelectorAll('[data-copy-target]').forEach(function (button) {
  var target = document.getElementById(button.dataset.copyTarget);
  var status = document.getElementById(button.dataset.copyStatus);
  var timer;
  button.addEventListener('click', async function () {
    var ok = true;
    try {
      await navigator.clipboard.writeText(target.textContent.trim());
    } catch (e) {
      ok = false;
    }
    if (status) {
      status.textContent = '';
      clearTimeout(timer);
      requestAnimationFrame(function () {
        status.textContent = ok ? button.dataset.okText : button.dataset.failText;
      });
      timer = setTimeout(function () { status.textContent = ''; }, 2500);
    }
  });
});
