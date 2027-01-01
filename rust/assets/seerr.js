// Small conveniences for Seerr's pages. Everything works without this file.
(function () {
  'use strict';

  function ready(fn) {
    if (document.readyState !== 'loading') fn();
    else document.addEventListener('DOMContentLoaded', fn);
  }

  ready(function () {
    // Buttons that show and hide a part of the page, such as menus
    document.querySelectorAll('[data-toggle]').forEach(function (button) {
      var target = document.getElementById(button.getAttribute('data-toggle'));
      if (!target) return;
      function set(open) {
        button.setAttribute('aria-expanded', open ? 'true' : 'false');
        target.classList.toggle('hidden', !open);
      }
      button.addEventListener('click', function (e) {
        e.stopPropagation();
        set(button.getAttribute('aria-expanded') !== 'true');
      });
      document.addEventListener('click', function (e) {
        if (
          !target.contains(e.target) &&
          button.getAttribute('aria-expanded') === 'true'
        )
          set(false);
      });
      document.addEventListener('keydown', function (e) {
        if (
          e.key === 'Escape' &&
          button.getAttribute('aria-expanded') === 'true'
        ) {
          set(false);
          button.focus();
        }
      });
    });

    // The menu on small screens, with the focus kept inside while it is open
    var panel = document.querySelector('[data-sidebar]');
    var opener = document.querySelector('[data-sidebar-open]');
    if (panel && opener) {
      var open = function () {
        panel.classList.remove('hidden');
        opener.setAttribute('aria-expanded', 'true');
        var first = panel.querySelector('a, button');
        if (first) first.focus();
      };
      var close = function () {
        panel.classList.add('hidden');
        opener.setAttribute('aria-expanded', 'false');
        opener.focus();
      };
      opener.addEventListener('click', open);
      panel.querySelectorAll('[data-sidebar-close]').forEach(function (b) {
        b.addEventListener('click', close);
      });
      panel.addEventListener('keydown', function (e) {
        if (e.key === 'Escape') close();
        if (e.key !== 'Tab') return;
        var items = panel.querySelectorAll('a, button');
        var firstItem = items[0];
        var lastItem = items[items.length - 1];
        if (e.shiftKey && document.activeElement === firstItem) {
          e.preventDefault();
          lastItem.focus();
        } else if (!e.shiftKey && document.activeElement === lastItem) {
          e.preventDefault();
          firstItem.focus();
        }
      });
    }

    // Lists that change the page as soon as something is chosen, such as the language.
    // They only send on change, never while someone is moving through the choices.
    document
      .querySelectorAll('select[data-autosubmit]')
      .forEach(function (select) {
        var form = select.form;
        var hidden = form && form.querySelector('[data-hide-with-js]');
        if (hidden) hidden.classList.add('sr-only');
        select.addEventListener('change', function () {
          if (form) form.submit();
        });
      });

    // Quick Connect: signs in by itself once the code is entered on the other device
    var qc = document.querySelector('form[data-quickconnect]');
    if (qc) {
      var secret = qc.querySelector('input[name=secret]').value;
      var status = qc.querySelector('[data-quickconnect-status]');
      var timer = setInterval(function () {
        fetch(
          '/api/v1/auth/jellyfin/quickconnect/check?secret=' +
            encodeURIComponent(secret),
          {
            credentials: 'same-origin',
          }
        )
          .then(function (r) {
            return r.ok ? r.json() : null;
          })
          .then(function (data) {
            if (data && data.authenticated) {
              clearInterval(timer);
              if (status)
                status.textContent = status.getAttribute('data-done') || '';
              qc.submit();
            }
          })
          .catch(function () {});
      }, 2000);
    }
  });
})();
