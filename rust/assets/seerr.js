// Small conveniences for Seerr's pages. Everything works without this file.
(function () {
  'use strict';

  function ready(fn) {
    if (document.readyState !== 'loading') fn();
    else document.addEventListener('DOMContentLoaded', fn);
  }

  var lang = document.documentElement.lang || 'en';

  // A toast, as Seerr's: announced to screen readers, gone after a while
  function toast(appearance, html) {
    var box = document.getElementById('toasts');
    var tpl = document.getElementById('toast-template');
    if (!box || !tpl || !html) return;
    var node = tpl.content.firstElementChild.cloneNode(true);
    node.setAttribute('data-toast', appearance);
    var icon = document.querySelector(
      '[data-toast="' + appearance + '"] [data-toast-icon]'
    );
    if (icon)
      node.querySelector('[data-toast-icon]').innerHTML = icon.innerHTML;
    node.querySelector('[data-toast-text]').innerHTML = html;
    box.appendChild(node);
    wireToast(node, appearance);
  }
  window.seerrToast = toast;

  function wireToast(node, appearance) {
    var close = node.querySelector('[data-toast-close]');
    var remove = function () {
      if (node.parentNode) node.parentNode.removeChild(node);
    };
    if (close) close.addEventListener('click', remove);
    // Errors stay until closed; the rest go after a while, as autoDismiss does
    if (appearance !== 'error') setTimeout(remove, 8000);
  }

  // Dates and times in the page's language
  function formatTimes(root) {
    var rtf =
      window.Intl && Intl.RelativeTimeFormat
        ? new Intl.RelativeTimeFormat(lang, { numeric: 'auto' })
        : null;
    root.querySelectorAll('time[data-fmt]').forEach(function (el) {
      var d = new Date(el.getAttribute('datetime'));
      if (isNaN(d.getTime())) return;
      var fmt = el.getAttribute('data-fmt');
      if (fmt === 'relative' && rtf) {
        var secs = Math.round((d.getTime() - Date.now()) / 1000);
        var units = [
          ['year', 31536000],
          ['month', 2592000],
          ['week', 604800],
          ['day', 86400],
          ['hour', 3600],
          ['minute', 60],
          ['second', 1],
        ];
        for (var i = 0; i < units.length; i++) {
          if (Math.abs(secs) >= units[i][1] || units[i][0] === 'second') {
            el.textContent = rtf.format(
              Math.round(secs / units[i][1]),
              units[i][0]
            );
            break;
          }
        }
        el.title = d.toLocaleString(lang);
      } else if (fmt === 'date') {
        el.textContent = d.toLocaleDateString(lang, {
          year: 'numeric',
          month: 'long',
          day: 'numeric',
        });
      } else if (fmt === 'datetime') {
        el.textContent = d.toLocaleString(lang, {
          year: 'numeric',
          month: 'short',
          day: 'numeric',
          hour: 'numeric',
          minute: '2-digit',
        });
      } else if (fmt === 'time') {
        el.textContent = d.toLocaleTimeString(lang);
      }
    });
  }

  // Rows that scroll sideways, moved a screenful at a time with their buttons
  function wireSliders(root) {
    root.querySelectorAll('[data-slider]').forEach(function (slider) {
      var list = slider.querySelector('ul');
      var prev = slider.querySelector('[data-slide="-1"]');
      var next = slider.querySelector('[data-slide="1"]');
      if (!list || !prev || !next) return;
      var update = function () {
        var max = list.scrollWidth - list.clientWidth - 5;
        prev.disabled = list.scrollLeft <= 5;
        next.disabled = list.scrollLeft >= max;
      };
      var move = function (dir) {
        var card = list.firstElementChild;
        var w = card ? card.getBoundingClientRect().width : 200;
        var visible = Math.max(1, Math.floor(list.clientWidth / w));
        list.scrollBy({ left: dir * visible * w, behavior: 'smooth' });
      };
      prev.addEventListener('click', function () {
        move(-1);
      });
      next.addEventListener('click', function () {
        move(1);
      });
      list.addEventListener('scroll', update, { passive: true });
      window.addEventListener('resize', update, { passive: true });
      update();
    });
  }

  // Action buttons send their form themselves and show the answer as a toast,
  // then the page is fetched again in the background so it shows the change
  function wireAsyncForms(root) {
    root.querySelectorAll('form[data-async]').forEach(function (form) {
      form.addEventListener('submit', function (e) {
        e.preventDefault();
        var button = form.querySelector('button[type=submit]');
        if (button) button.disabled = true;
        fetch(form.action, {
          method: 'POST',
          body: new URLSearchParams(new FormData(form)),
          credentials: 'same-origin',
          headers: { 'X-Seerr-Async': '1' },
        })
          .then(function (r) {
            return r.json();
          })
          .then(function (data) {
            if (data && data.message) toast(data.appearance, data.message);
            return refresh();
          })
          .catch(function () {
            form.submit();
          })
          .finally(function () {
            if (button) button.disabled = false;
          });
      });
    });
  }

  // Fetches this page again and swaps in the main part, keeping the focus
  // on the same control where it can
  function refresh() {
    var main = document.getElementById('main-content');
    if (!main) return Promise.resolve();
    var active = document.activeElement;
    var label = active && active.getAttribute('aria-label');
    return fetch(location.href, { credentials: 'same-origin' })
      .then(function (r) {
        return r.text();
      })
      .then(function (html) {
        var doc = new DOMParser().parseFromString(html, 'text/html');
        var fresh = doc.getElementById('main-content');
        if (!fresh) return;
        main.innerHTML = fresh.innerHTML;
        wire(main);
        if (label) {
          var again = main.querySelector(
            '[aria-label="' + label.replace(/"/g, '\\"') + '"]'
          );
          if (again) again.focus();
        }
      });
  }

  // "Load More": the next page's cards are added to this list
  function wireLoadMore(root) {
    root.querySelectorAll('a[data-load-more]').forEach(function (link) {
      link.addEventListener('click', function (e) {
        e.preventDefault();
        link.classList.add('opacity-50');
        var loaded = link.href;
        fetch(loaded, { credentials: 'same-origin' })
          .then(function (r) {
            return r.text();
          })
          .then(function (html) {
            var doc = new DOMParser().parseFromString(html, 'text/html');
            var list = link.closest('.mt-6').previousElementSibling;
            var more = doc.querySelector('ul.cards-vertical');
            if (list && more) {
              var first = more.firstElementChild;
              while (more.firstElementChild)
                list.appendChild(more.firstElementChild);
              if (first) {
                var a = first.querySelector('a');
                if (a) a.focus();
              }
              wire(list);
            }
            var next = doc.querySelector('a[data-load-more]');
            if (next) {
              link.href = next.href;
              link.classList.remove('opacity-50');
            } else {
              link.parentNode.removeChild(link);
            }
            history.replaceState(null, '', loaded);
          });
      });
    });
  }

  function wire(root) {
    formatTimes(root);
    wireSliders(root);
    wireAsyncForms(root);
    wireLoadMore(root);
  }

  ready(function () {
    wire(document);
    document.querySelectorAll('[data-toast]').forEach(function (t) {
      if (t.closest('template')) return;
      wireToast(t, t.getAttribute('data-toast'));
    });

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
