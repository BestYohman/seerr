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
    if (appearance !== 'error' && appearance !== 'warning')
      setTimeout(remove, 8000);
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
      } else if (fmt === 'logtime') {
        el.textContent = d.toLocaleString(lang, {
          year: 'numeric',
          month: 'short',
          day: '2-digit',
          hour: 'numeric',
          minute: 'numeric',
          second: 'numeric',
        });
      } else if (fmt === 'time') {
        el.textContent = d.toLocaleTimeString(lang);
      } else if (fmt === 'utcdate') {
        el.textContent = d.toLocaleDateString(lang, {
          year: 'numeric',
          month: 'long',
          day: 'numeric',
          timeZone: 'UTC',
        });
      }
    });
    // Numbers: money in dollars, and days from now ("tomorrow")
    root.querySelectorAll('data[data-num]').forEach(function (el) {
      var v = Number(el.getAttribute('value'));
      var kind = el.getAttribute('data-num');
      try {
        if (kind === 'usd') {
          el.textContent = new Intl.NumberFormat(lang, {
            style: 'currency',
            currency: 'USD',
          }).format(v);
        } else if (kind === 'days' && Intl.RelativeTimeFormat) {
          el.textContent = new Intl.RelativeTimeFormat(lang, {
            numeric: 'auto',
          }).format(v, 'day');
        } else if (kind === 'compact') {
          el.textContent = new Intl.NumberFormat(lang, {
            notation: 'compact',
            compactDisplay: 'short',
            maximumFractionDigits: 1,
          }).format(v);
        } else if (kind === 'number') {
          el.textContent = new Intl.NumberFormat(lang).format(v);
        } else if (kind === 'percent') {
          el.textContent = new Intl.NumberFormat(lang, {
            style: 'percent',
            maximumFractionDigits: 2,
          }).format(v);
        }
      } catch {
        /* keep the server's text */
      }
    });
    // Lists of names, joined as the page's language joins them
    if (window.Intl && Intl.ListFormat) {
      var lists = new Intl.ListFormat(lang, { type: 'conjunction' });
      root.querySelectorAll('[data-list]').forEach(function (el) {
        try {
          el.textContent = lists.format(
            JSON.parse(el.getAttribute('data-list'))
          );
        } catch {
          /* keep the server's text */
        }
      });
    }
    // A book cover that does not load shows the book icon instead
    root.querySelectorAll('[data-cover] img').forEach(function (img) {
      var swap = function () {
        var icon = img.parentNode.querySelector('[data-cover-fallback]');
        if (icon) icon.classList.remove('hidden');
        img.remove();
      };
      if (img.complete && img.naturalWidth === 0) swap();
      else img.addEventListener('error', swap);
    });
    // Names of languages and countries in the page's language
    if (window.Intl && Intl.DisplayNames) {
      root.querySelectorAll('[data-display]').forEach(function (el) {
        try {
          var name = new Intl.DisplayNames([lang], {
            type: el.getAttribute('data-display'),
            fallback: 'none',
          }).of(el.getAttribute('data-code'));
          if (name) el.textContent = name;
        } catch {
          /* keep the server's text */
        }
      });
    }
  }

  // Tooltips, as Seerr's: on pointer or keyboard focus
  var tipBox;
  function wireTips(root) {
    root.querySelectorAll('[data-tip]').forEach(function (el) {
      var show = function () {
        if (!tipBox) {
          tipBox = document.createElement('div');
          tipBox.className =
            'pointer-events-none fixed z-50 rounded border border-gray-600 bg-gray-800 px-2 py-1 text-sm font-normal text-gray-100 shadow';
          tipBox.setAttribute('aria-hidden', 'true');
          document.body.appendChild(tipBox);
        }
        tipBox.textContent = el.getAttribute('data-tip');
        var r = el.getBoundingClientRect();
        tipBox.style.display = 'block';
        var top = r.top - tipBox.offsetHeight - 6;
        tipBox.style.top = (top < 0 ? r.bottom + 6 : top) + 'px';
        tipBox.style.left =
          Math.max(
            4,
            Math.min(
              window.innerWidth - tipBox.offsetWidth - 4,
              r.left + r.width / 2 - tipBox.offsetWidth / 2
            )
          ) + 'px';
      };
      var hide = function () {
        if (tipBox) tipBox.style.display = 'none';
      };
      el.addEventListener('mouseenter', show);
      el.addEventListener('mouseleave', hide);
      el.addEventListener('focusin', show);
      el.addEventListener('focusout', hide);
    });
  }

  // Menus beside buttons close when something else is clicked
  function wireMenus(root) {
    root.querySelectorAll('details[data-menu]').forEach(function (d) {
      d.addEventListener('toggle', function () {
        if (!d.open) return;
        var first = d.querySelector('a, button');
        if (first) first.focus();
      });
    });
  }
  document.addEventListener('click', function (e) {
    document
      .querySelectorAll('details[data-menu][open], details[data-confirm][open]')
      .forEach(function (d) {
        if (!d.contains(e.target)) d.open = false;
      });
  });

  // "Show More" for lists that start short, such as a film's studios
  function wireShowMore(root) {
    root.querySelectorAll('button[data-show-more]').forEach(function (b) {
      var group = b.getAttribute('data-show-more');
      b.addEventListener('click', function () {
        var open = b.getAttribute('aria-expanded') !== 'true';
        b.setAttribute('aria-expanded', open ? 'true' : 'false');
        document
          .querySelectorAll('[data-more="' + group + '"]')
          .forEach(function (el) {
            el.classList.toggle('hidden', !open);
          });
        var label = b.querySelector('[data-more-label]');
        if (label)
          label.textContent = b.getAttribute(
            open ? 'data-less-text' : 'data-more-text'
          );
        b.querySelector('[data-more-icon]').classList.toggle('hidden', open);
        b.querySelector('[data-less-icon]').classList.toggle('hidden', !open);
      });
    });
  }

  // A long text shown cut short opens fully when clicked (the whole text is
  // always there for screen readers)
  function wireClamp(root) {
    root.querySelectorAll('[data-clamp-toggle]').forEach(function (el) {
      el.addEventListener('click', function () {
        var p = el.querySelector('p');
        if (p) p.classList.toggle('line-clamp-6');
      });
    });
  }

  // Backgrounds that change from one picture to the next, as ImageFader
  function wireFaders(root) {
    root.querySelectorAll('[data-fader]').forEach(function (f) {
      var slides = f.children;
      if (slides.length < 2) return;
      var i = 0;
      setInterval(function () {
        slides[i].classList.replace('opacity-100', 'opacity-0');
        i = (i + 1) % slides.length;
        slides[i].classList.replace('opacity-0', 'opacity-100');
      }, 6000);
    });
  }

  // Dialogs: a new server or user fills in the choices that depend on it;
  // "all" switches turn every open row on or off; a request limit stops more
  // rows being turned on once it is reached
  function wireDialogs(root) {
    root.querySelectorAll('select[data-dialog-refresh]').forEach(function (s) {
      s.addEventListener('change', function () {
        var form = s.form;
        var op = document.createElement('input');
        op.type = 'hidden';
        op.name = 'op';
        op.value = 'refresh';
        form.appendChild(op);
        form.submit();
      });
    });
    root.querySelectorAll('[data-quota-left], table').forEach(function (box) {
      var form = box.closest('form');
      if (!form || box.getAttribute('data-wired')) return;
      box.setAttribute('data-wired', '1');
      var all = form.querySelector(
        'input[name=allSeasons], input[name=allParts], input[name=allUsers]'
      );
      if (!all) return;
      var rowName = {
        allSeasons: 'season',
        allParts: 'part',
        allUsers: 'user',
      }[all.name];
      var rows = function () {
        return Array.prototype.filter.call(
          form.querySelectorAll('input[name=' + rowName + ']'),
          function (c) {
            return !c.hasAttribute('data-locked');
          }
        );
      };
      form
        .querySelectorAll('input[name=' + rowName + ']:disabled')
        .forEach(function (c) {
          c.setAttribute('data-locked', '1');
        });
      var quotaBox = form.querySelector('[data-quota-left]');
      var left = quotaBox
        ? Number(quotaBox.getAttribute('data-quota-left'))
        : null;
      var update = function () {
        var open = rows();
        var on = open.filter(function (c) {
          return c.checked;
        }).length;
        all.checked = open.length > 0 && on === open.length;
        // The OK button's words, look and state follow the count chosen
        var byCount = form.querySelector('[data-ok-by-count]');
        var ok = form.querySelector('button[name=op][value=ok]');
        if (byCount && ok) {
          var texts = JSON.parse(byCount.getAttribute('data-ok-by-count'));
          var label = ok.querySelector('span') || ok;
          label.textContent = texts[Math.min(on, texts.length - 1)];
          ok.className = byCount.getAttribute(
            on === 0 ? 'data-ok-look-empty' : 'data-ok-look-some'
          );
          if (byCount.hasAttribute('data-ok-off-empty')) ok.disabled = on === 0;
        }
        if (left !== null) {
          open.forEach(function (c) {
            c.disabled = !c.checked && on >= left;
            c.parentNode.classList.toggle('opacity-50', c.disabled);
          });
        }
      };
      all.addEventListener('change', function () {
        var open = rows();
        var turnOn = all.checked && (left === null || open.length <= left);
        open.forEach(function (c) {
          c.checked = turnOn;
        });
        update();
      });
      rows().forEach(function (c) {
        c.addEventListener('change', update);
      });
      update();
    });
  }

  // The comment box of an issue: the close and reopen buttons say whether a
  // comment goes with them, and Comment waits for some text
  function wireCommentForms(root) {
    root.querySelectorAll('form[data-comment-form]').forEach(function (form) {
      var box = form.querySelector('textarea');
      var update = function () {
        var has = box.value.trim() !== '';
        form.querySelectorAll('[data-with-text]').forEach(function (b) {
          b.querySelector('[data-label]').textContent = b.getAttribute(
            has ? 'data-with-text' : 'data-without-text'
          );
        });
        form.querySelectorAll('[data-needs-text]').forEach(function (b) {
          b.disabled = !has;
        });
      };
      box.addEventListener('input', update);
      update();
    });
  }

  // The permission list: a change keeps the others in step, as Seerr's
  // PermissionOption does, and the value is sent as it stands
  function wirePermissions(root) {
    root.querySelectorAll('[data-permissions]').forEach(function (box) {
      var form = box.closest('form');
      var prior = box.querySelector('input[name=priorPermissions]');
      var value = Number(prior.value);
      var live = document.createElement('input');
      live.type = 'hidden';
      live.name = 'livePermissions';
      live.value = value;
      box.appendChild(live);
      var movie4k = box.hasAttribute('data-movie4k');
      var series4k = box.hasAttribute('data-series4k');
      var actingOwner = box.hasAttribute('data-acting-owner');
      var editingOwner = box.hasAttribute('data-editing-owner');
      var ADMIN = 2;
      var has = function (bits, type) {
        if (value & ADMIN) return true;
        if (type === 'or') return (value & bits) !== 0;
        return (value & bits) === bits;
      };
      var auto = [128, 256, 512, 32768, 65536, 131072];
      var inputs = box.querySelectorAll('input[data-bit]');
      var update = function () {
        inputs.forEach(function (c) {
          var bit = Number(c.getAttribute('data-bit'));
          var parent = Number(c.getAttribute('data-parent'));
          var top = c.hasAttribute('data-top');
          var disabled = false;
          var checked = has(bit, 'and');
          if (
            (top && editingOwner) ||
            (bit !== ADMIN && value & ADMIN) ||
            (auto.indexOf(bit) >= 0 && has(16, 'and')) ||
            (parent && has(parent, 'and'))
          ) {
            disabled = true;
            checked = true;
          }
          if (!(top && actingOwner) && bit === ADMIN) disabled = true;
          var reqs = JSON.parse(c.getAttribute('data-requires') || '[]');
          var unmet = !reqs.every(function (r) {
            return has(r[0], r[1]);
          });
          var four =
            ((bit === 1024 || bit === 32768) && (!movie4k || !series4k)) ||
            ((bit === 2048 || bit === 65536) && !movie4k) ||
            ((bit === 4096 || bit === 131072) && !series4k);
          if (unmet || four) {
            disabled = true;
            checked = false;
          }
          c.disabled = disabled;
          c.checked = checked;
          c.closest('.relative').classList.toggle('opacity-50', disabled);
        });
        live.value = value;
      };
      inputs.forEach(function (c) {
        c.addEventListener('change', function () {
          var bit = Number(c.getAttribute('data-bit'));
          value = (value & bit) === bit ? value - bit : value + bit;
          update();
        });
      });
      if (form) update();
    });
  }

  // "Select all" boxes for lists of rows, and buttons that wait for a choice
  function wireSelections(root) {
    root.querySelectorAll('[data-select-all]').forEach(function (all) {
      var group = all.getAttribute('data-select-all');
      var rows = function () {
        return document.querySelectorAll('[data-select="' + group + '"]');
      };
      var buttons = document.querySelectorAll(
        '[data-needs-selection="' + group + '"]'
      );
      var update = function () {
        var list = Array.prototype.slice.call(rows());
        var on = list.filter(function (c) {
          return c.checked;
        }).length;
        all.checked = list.length > 0 && on === list.length;
        buttons.forEach(function (b) {
          b.disabled = on === 0;
        });
      };
      all.addEventListener('change', function () {
        rows().forEach(function (c) {
          c.checked = all.checked;
        });
        update();
      });
      rows().forEach(function (c) {
        c.addEventListener('change', update);
      });
      update();
    });
    // A checkbox that turns another field off, such as "generate a password"
    root.querySelectorAll('input[data-disables]').forEach(function (c) {
      var target = document.getElementById(c.getAttribute('data-disables'));
      if (!target) return;
      var update = function () {
        target.disabled = c.checked;
        if (c.checked) target.value = '';
        var row = target.closest('.form-row');
        if (row) row.classList.toggle('opacity-50', c.checked);
      };
      c.addEventListener('change', update);
      update();
    });
    // A checkbox that turns a group of fields on, such as a quota override
    root.querySelectorAll('input[data-enables]').forEach(function (c) {
      var box = document.querySelector(c.getAttribute('data-enables'));
      if (!box) return;
      var update = function () {
        box.querySelectorAll('select, input').forEach(function (f) {
          f.disabled = !c.checked;
        });
        box.classList.toggle('opacity-50', !c.checked);
      };
      c.addEventListener('change', update);
      update();
    });
    // QuotaSelector: the words after the number only when there is a limit
    root.querySelectorAll('[data-quota]').forEach(function (q) {
      var limit = q.querySelector('select');
      var units = q.querySelector('[data-quota-units]');
      if (!limit || !units) return;
      limit.addEventListener('change', function () {
        units.classList.toggle('hidden', limit.value === '0');
      });
    });
    // SensitiveInput: show or hide what was typed
    root.querySelectorAll('button[data-reveal]').forEach(function (b) {
      var field = document.getElementById(b.getAttribute('data-reveal'));
      if (!field) return;
      b.addEventListener('click', function () {
        var hidden = field.type === 'password';
        field.type = hidden ? 'text' : 'password';
        b.setAttribute(
          'aria-label',
          b.getAttribute(hidden ? 'data-hide' : 'data-show')
        );
        b.querySelector('[data-eye-closed]').classList.toggle('hidden', hidden);
        b.querySelector('[data-eye-open]').classList.toggle('hidden', !hidden);
      });
    });
  }

  // Lists of fields that grow, such as Discord user IDs or custom headers
  function wireRepeats(root) {
    root.querySelectorAll('[data-repeat]').forEach(function (box) {
      var template = box.querySelector('template[data-repeat-template]');
      // With data-repeat-empty the list may have no rows at all
      var canEmpty = box.hasAttribute('data-repeat-empty');
      var rows = function () {
        return box.querySelectorAll(':scope > [data-repeat-row]');
      };
      var blank = function (row) {
        return Array.prototype.every.call(
          row.querySelectorAll('input'),
          function (i) {
            return !i.value;
          }
        );
      };
      // The server adds a spare empty row for use without the script
      var all = rows();
      if (all.length > (canEmpty ? 0 : 1)) {
        var last = all[all.length - 1];
        if (blank(last)) last.parentNode.removeChild(last);
      }
      var update = function () {
        var list = rows();
        list.forEach(function (r) {
          var b = r.querySelector('[data-repeat-remove]');
          if (b) b.classList.toggle('hidden', !canEmpty && list.length < 2);
        });
      };
      box.addEventListener('click', function (e) {
        var remove = e.target.closest('[data-repeat-remove]');
        if (remove) {
          remove.closest('[data-repeat-row]').remove();
          update();
          var add = box.querySelector('[data-repeat-add]');
          if (add) add.focus();
          return;
        }
        var adding = e.target.closest('[data-repeat-add]');
        if (adding) {
          var list = rows();
          var copy = template
            ? template.content.firstElementChild.cloneNode(true)
            : list[list.length - 1].cloneNode(true);
          copy.querySelectorAll('input').forEach(function (i) {
            i.value = '';
          });
          if (list.length) list[list.length - 1].after(copy);
          else adding.before(copy);
          copy.querySelector('input').focus();
          update();
        }
      });
      update();
    });
    // A text box shown as dots, with a button to show what was typed
    root.querySelectorAll('button[data-reveal-area]').forEach(function (b) {
      var area = document.getElementById(b.getAttribute('data-reveal-area'));
      if (!area) return;
      b.addEventListener('click', function () {
        var hidden = area.style.webkitTextSecurity !== 'none';
        area.style.webkitTextSecurity = hidden ? 'none' : 'disc';
        b.setAttribute(
          'aria-label',
          b.getAttribute(hidden ? 'data-hide' : 'data-show')
        );
        b.querySelector('[data-eye-closed]').classList.toggle('hidden', hidden);
        b.querySelector('[data-eye-open]').classList.toggle('hidden', !hidden);
      });
    });
  }

  // Settings pages: parts shown by other fields, copy buttons, importing
  // and clearing blocklisted tags, notification agents
  function wireSettings(root) {
    // Discover rows move up and down without a trip to the server; the
    // order is saved with Save
    root.querySelectorAll('[data-slider-list]').forEach(function (list) {
      var update = function () {
        var rows = list.querySelectorAll('[data-slider-row]');
        rows.forEach(function (row, i) {
          row.querySelector('[data-move="up"]').disabled = i === 0;
          row.querySelector('[data-move="down"]').disabled =
            i === rows.length - 1;
        });
      };
      list.addEventListener('click', function (e) {
        var b = e.target.closest('[data-move]');
        if (!b) return;
        e.preventDefault();
        var row = b.closest('[data-slider-row]');
        var up = b.getAttribute('data-move') === 'up';
        var other = up ? row.previousElementSibling : row.nextElementSibling;
        if (!other) return;
        if (up) other.before(row);
        else other.after(row);
        update();
        // The focus stays on the button, or the other one at an end
        var again = row.querySelector(
          '[data-move="' + (up ? 'up' : 'down') + '"]'
        );
        if (again.disabled)
          again = row.querySelector(
            '[data-move="' + (up ? 'down' : 'up') + '"]'
          );
        again.focus();
        var live = document.getElementById('toasts');
        if (live && b.getAttribute('aria-label')) {
          var note = document.createElement('span');
          note.className = 'sr-only';
          note.textContent = b.getAttribute('aria-label');
          live.appendChild(note);
          setTimeout(function () {
            note.remove();
          }, 3000);
        }
      });
    });
    // Ticking a notification type turns the agent on
    root.querySelectorAll('input[data-auto-enable]').forEach(function (on) {
      var form = on.closest('form');
      form.addEventListener('change', function (e) {
        if (e.target.name === 'types' && e.target.checked) on.checked = true;
      });
    });
    // Plex: a server found on plex.tv fills in its address
    root.querySelectorAll('select[data-plex-preset]').forEach(function (s) {
      s.addEventListener('change', function () {
        var o = s.options[s.selectedIndex];
        if (!o || !o.getAttribute('data-address')) return;
        var form = s.form;
        form.querySelector('#hostname').value = o.getAttribute('data-address');
        form.querySelector('#port').value = o.getAttribute('data-port');
        var ssl = form.querySelector('#useSsl');
        ssl.checked = o.getAttribute('data-ssl') === 'true';
        ssl.dispatchEvent(new Event('change', { bubbles: true }));
      });
    });
    // http:// or https:// in front of a host name, as its SSL box says
    root.querySelectorAll('[data-scheme-for]').forEach(function (p) {
      var box = document.getElementById(p.getAttribute('data-scheme-for'));
      if (!box) return;
      box.addEventListener('change', function () {
        p.textContent = box.checked ? 'https://' : 'http://';
      });
    });
    // Jellyfin: turning SSL on or off sets the usual port
    root.querySelectorAll('input[data-ssl-port]').forEach(function (c) {
      var port = document.getElementById(c.getAttribute('data-ssl-port'));
      if (!port) return;
      c.addEventListener('change', function () {
        port.value = c.checked ? '443' : '8096';
      });
    });
    // Number boxes that keep only digits, as the audiobook limits do
    root.querySelectorAll('input[data-digits-only]').forEach(function (i) {
      i.addEventListener('input', function () {
        var clean = i.value.replace(/\D/g, '');
        if (clean !== i.value) i.value = clean;
      });
    });
    // Two checkboxes of which only one can be on
    root.querySelectorAll('input[data-excludes]').forEach(function (c) {
      var other = document.getElementById(c.getAttribute('data-excludes'));
      if (!other) return;
      c.addEventListener('change', function () {
        other.disabled = c.checked;
      });
    });
    root.querySelectorAll('[data-https-warning]').forEach(function (w) {
      w.classList.toggle('hidden', location.protocol === 'https:');
    });
    root.querySelectorAll('[data-reset-payload]').forEach(function (b) {
      b.addEventListener('click', function (e) {
        var area = document.getElementById('webhook-json-payload');
        if (!area) return;
        e.preventDefault();
        area.value = b.getAttribute('data-reset-payload');
        toast('success', b.getAttribute('data-reset-done'));
      });
    });
    root.querySelectorAll('button[data-sending]').forEach(function (b) {
      b.addEventListener('click', function () {
        toast('info', b.getAttribute('data-sending'));
      });
    });
    root.querySelectorAll('[data-show-when]').forEach(function (part) {
      var form = part.closest('form') || document;
      var tests = part.getAttribute('data-show-when').split(' ');
      var field = function (name) {
        return form.querySelector('[name="' + name + '"]');
      };
      var update = function () {
        var show = tests.every(function (t) {
          var m = t.match(/^([\w.-]+)(:on|:off|!=|=)(.*)$/);
          if (!m) return true;
          var f = field(m[1]);
          if (!f) return true;
          if (m[2] === ':on') return f.checked;
          if (m[2] === ':off') return !f.checked;
          var value = f.type === 'checkbox' ? String(f.checked) : f.value;
          // Several values: field=a|b
          var any = m[3].split('|').indexOf(value) >= 0;
          return m[2] === '=' ? any : !any;
        });
        part.classList.toggle('hidden', !show);
      };
      form.addEventListener('change', update);
      update();
    });
    // Copying a fixed text, such as a log line
    root.querySelectorAll('[data-copy-text]').forEach(function (b) {
      b.addEventListener('click', function () {
        var text = b.getAttribute('data-copy-text');
        var done = function () {
          toast('success', b.getAttribute('data-copied'));
        };
        if (navigator.clipboard && navigator.clipboard.writeText)
          navigator.clipboard.writeText(text).then(done);
      });
    });
    // A list that applies its choice at once
    root
      .querySelectorAll('select[data-submit-on-change]')
      .forEach(function (s) {
        s.addEventListener('change', function () {
          s.form.submit();
        });
      });
    // Parts that stay up to date while the page is open, as Seerr's do;
    // left alone while the focus is inside them
    root.querySelectorAll('[data-auto-refresh][id]').forEach(function (part) {
      var every = Number(part.getAttribute('data-auto-refresh')) || 5000;
      var id = part.id;
      var timer = setInterval(function () {
        var now = document.getElementById(id);
        if (!now || !now.hasAttribute('data-auto-refresh')) {
          clearInterval(timer);
          return;
        }
        if (document.hidden || now.contains(document.activeElement)) return;
        if (now.querySelector('details[open]')) return;
        fetch(location.href, { credentials: 'same-origin' })
          .then(function (r) {
            return r.ok ? r.text() : null;
          })
          .then(function (html) {
            if (!html) return;
            var doc = new DOMParser().parseFromString(html, 'text/html');
            var fresh = doc.getElementById(id);
            var current = document.getElementById(id);
            if (!fresh || !current) return;
            if (current.contains(document.activeElement)) return;
            if (fresh.innerHTML === current.innerHTML) return;
            current.innerHTML = fresh.innerHTML;
            wire(current);
          });
      }, every);
    });
    root.querySelectorAll('[data-copy-from]').forEach(function (b) {
      b.addEventListener('click', function () {
        var f = document.getElementById(b.getAttribute('data-copy-from'));
        if (!f) return;
        var text = f.seerrPicker ? f.seerrPicker.value() : f.value;
        if (!text) return;
        var done = function () {
          toast('info', b.getAttribute('data-copied'));
        };
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(text).then(done);
        } else {
          var t = document.createElement('textarea');
          t.value = text;
          document.body.appendChild(t);
          t.select();
          document.execCommand('copy');
          t.remove();
          done();
        }
      });
    });
    root.querySelectorAll('[data-menu-close]').forEach(function (b) {
      b.addEventListener('click', function () {
        var d = b.closest('details');
        if (d) {
          d.open = false;
          var s = d.querySelector('summary');
          if (s) s.focus();
        }
      });
    });
    root.querySelectorAll('[data-clear-picker]').forEach(function (b) {
      b.addEventListener('click', function () {
        var f = document.getElementById(b.getAttribute('data-clear-picker'));
        if (f && f.seerrPicker) f.seerrPicker.set([]);
        else if (f) f.value = '';
        var d = b.closest('details');
        if (d) d.open = false;
        if (f) f.focus();
      });
    });
    root
      .querySelectorAll('textarea[data-import-into]')
      .forEach(function (area) {
        var box = area.closest('div');
        var apply = box.querySelector('[data-import-apply]');
        var errors = box.querySelector('[data-import-error]');
        var fail = function (list) {
          errors.innerHTML = '';
          list.forEach(function (m) {
            var d = document.createElement('div');
            d.textContent = m;
            errors.appendChild(d);
          });
          errors.classList.toggle('hidden', list.length === 0);
        };
        apply.addEventListener('click', function () {
          var value = area.value;
          if (!value) return fail([area.getAttribute('data-required')]);
          if (!/^(?:\d+,)*\d+$/.test(value))
            return fail([area.getAttribute('data-format')]);
          var ids = value.split(',');
          Promise.all(
            ids.map(function (id) {
              return fetch('/api/v1/keyword/' + id, {
                credentials: 'same-origin',
              })
                .then(function (r) {
                  return r.ok ? r.json() : null;
                })
                .catch(function () {
                  return null;
                });
            })
          ).then(function (found) {
            var bad = [];
            found.forEach(function (k, i) {
              if (!k)
                bad.push(
                  area
                    .getAttribute('data-invalid')
                    .replace('{keywordId}', ids[i])
                );
            });
            if (bad.length) return fail(bad);
            fail([]);
            var f = document.getElementById(
              area.getAttribute('data-import-into')
            );
            var list = found.map(function (k) {
              return { id: k.id, name: k.name };
            });
            if (f && f.seerrPicker) f.seerrPicker.set(list);
            else if (f) f.value = value;
            area.value = '';
            var d = area.closest('details');
            if (d) d.open = false;
          });
        });
      });
  }

  // Lists of sections go to the chosen one at once
  function wireNavigate(root) {
    root.querySelectorAll('select[data-navigate]').forEach(function (s) {
      s.addEventListener('change', function () {
        location.href = s.value;
      });
    });
  }

  // Search boxes on list pages look as you type, as Seerr's do
  function wireLiveSearch(root) {
    root
      .querySelectorAll('input[data-search-as-you-type]')
      .forEach(function (input) {
        var timer;
        input.addEventListener('input', function () {
          clearTimeout(timer);
          timer = setTimeout(function () {
            var form = input.form;
            var params = new URLSearchParams(new FormData(form));
            var url = form.action.split('?')[0] + '?' + params.toString();
            fetch(url, { credentials: 'same-origin' })
              .then(function (r) {
                return r.text();
              })
              .then(function (html) {
                var doc = new DOMParser().parseFromString(html, 'text/html');
                var fresh = doc.getElementById('main-content');
                var main = document.getElementById('main-content');
                if (!fresh || !main) return;
                var pos = input.selectionStart;
                main.innerHTML = fresh.innerHTML;
                history.replaceState(null, '', url);
                wire(main);
                var again = main.querySelector(
                  'input[data-search-as-you-type]'
                );
                if (again) {
                  again.focus();
                  try {
                    again.setSelectionRange(pos, pos);
                  } catch {
                    /* not every input has a caret */
                  }
                }
              });
          }, 500);
        });
      });
  }

  // Parts that load when they open, such as the episodes of a season
  function wireLazyPanels(root) {
    root.querySelectorAll('details[data-load]').forEach(function (d) {
      d.addEventListener('toggle', function () {
        if (!d.open || d.getAttribute('data-loaded')) return;
        d.setAttribute('data-loaded', '1');
        var panel = d.querySelector('[data-panel]');
        fetch(d.getAttribute('data-load'), {
          credentials: 'same-origin',
          headers: { 'X-Seerr-Fragment': '1' },
        })
          .then(function (r) {
            return r.text();
          })
          .then(function (html) {
            var doc = new DOMParser().parseFromString(html, 'text/html');
            var part = doc.querySelector('[data-season]') || doc.body;
            panel.innerHTML = '';
            panel.appendChild(part);
            wire(panel);
          })
          .catch(function () {
            d.removeAttribute('data-loaded');
          });
      });
    });
  }

  // Title pages look again every so often while something downloads, and
  // until it is there after that, as Seerr's do
  var sawDownload = false;
  var refreshTimer;
  function wireRefresh(root) {
    if (root !== document && root.id !== 'main-content') return;
    var page = root.querySelector('[data-refresh], [data-processing]');
    clearTimeout(refreshTimer);
    if (!page) return;
    var every = page.getAttribute('data-refresh');
    if (every) sawDownload = true;
    var wait = every
      ? Number(every)
      : sawDownload && page.getAttribute('data-processing')
        ? 15000
        : 0;
    if (!wait) return;
    refreshTimer = setTimeout(function () {
      // Not while something on the page is in use
      if (document.querySelector('details[open]')) return wireRefresh(root);
      refresh();
    }, wait);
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
        // Where the focus was, before the button is turned off
        var from = document.activeElement;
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
            return refresh(from);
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
  function refresh(from) {
    var main = document.getElementById('main-content');
    if (!main) return Promise.resolve();
    var active = from || document.activeElement;
    var label = active && active.getAttribute('aria-label');
    var key = active && active.getAttribute('data-focus-key');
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
        var again = label
          ? main.querySelector(
              '[aria-label="' + label.replace(/"/g, '\\"') + '"]'
            )
          : null;
        // A control that went away, such as a Request button: the focus goes
        // to what belongs to the same thing, such as its title
        if (!again && key) {
          var same = main.querySelectorAll(
            '[data-focus-key="' + key.replace(/"/g, '\\"') + '"]'
          );
          again =
            Array.prototype.filter.call(same, function (el) {
              return el.tagName === active.tagName;
            })[0] || same[0];
        }
        if (again) again.focus();
      });
  }

  // "Load More": the next page's cards are added to this list
  function wireLoadMore(root) {
    root.querySelectorAll('a[data-load-more]').forEach(function (link) {
      link.addEventListener('click', function (e) {
        e.preventDefault();
        link.classList.add('opacity-50');
        var loaded = link.href;
        fetch(loaded, {
          credentials: 'same-origin',
          headers: { 'X-Seerr-Fragment': '1' },
        })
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

  // Search-and-pick fields (keywords, studios): the typed text searches, the
  // chosen ones are kept in the form's own field as their ids
  var pickerCount = 0;
  function wirePickers(root) {
    root.querySelectorAll('input[data-picker]').forEach(function (input) {
      if (input.getAttribute('data-picked')) return;
      input.setAttribute('data-picked', '1');
      var source = input.getAttribute('data-picker');
      var sep = input.getAttribute('data-multi');
      var lookup =
        input.getAttribute('data-picker-lookup') ||
        (source.indexOf('company') >= 0 ? '/studio/' : '/keyword/');
      // The field the answer names things by, and the search parameter
      var labelKey = input.getAttribute('data-picker-label') || 'name';
      var param = input.getAttribute('data-picker-param') || 'query';
      var hidden = document.createElement('input');
      hidden.type = 'hidden';
      hidden.name = input.name;
      hidden.value = input.value;
      input.removeAttribute('name');
      input.value = '';
      input.removeAttribute('inputmode');
      var id = 'picker-' + ++pickerCount;
      input.setAttribute('role', 'combobox');
      input.setAttribute('aria-autocomplete', 'list');
      input.setAttribute('aria-expanded', 'false');
      input.setAttribute('aria-controls', id);
      input.setAttribute('autocomplete', 'off');
      var chosen = document.createElement('ul');
      chosen.className = 'mb-2 flex flex-wrap gap-2';
      var list = document.createElement('ul');
      list.id = id;
      list.setAttribute('role', 'listbox');
      list.className =
        'absolute z-50 mt-1 hidden max-h-60 w-full overflow-auto rounded-md bg-gray-700 py-1 text-sm ring-1 ring-gray-500';
      var live = document.createElement('div');
      live.className = 'sr-only';
      live.setAttribute('role', 'status');
      var wrap = document.createElement('div');
      wrap.className = 'relative';
      input.parentNode.insertBefore(wrap, input);
      wrap.appendChild(hidden);
      wrap.appendChild(chosen);
      wrap.appendChild(input);
      wrap.appendChild(list);
      wrap.appendChild(live);
      var items = [];
      var active = -1;
      var ids = function () {
        return hidden.value
          ? hidden.value.split(sep || ',').filter(Boolean)
          : [];
      };
      var addChip = function (value, name) {
        var li = document.createElement('li');
        var b = document.createElement('button');
        b.type = 'button';
        b.className =
          'inline-flex items-center rounded-full bg-indigo-600 px-3 py-1 text-sm text-white hover:bg-indigo-500';
        b.textContent = name + ' ×';
        b.setAttribute(
          'aria-label',
          (document.documentElement.getAttribute('data-label-remove') ||
            'Remove') +
            ' ' +
            name
        );
        b.addEventListener('click', function () {
          hidden.value = ids()
            .filter(function (v) {
              return v !== value;
            })
            .join(sep || ',');
          li.parentNode.removeChild(li);
          input.focus();
        });
        li.appendChild(b);
        chosen.appendChild(li);
      };
      // For other parts of the page: what is chosen, and changing it
      input.seerrPicker = {
        value: function () {
          return hidden.value;
        },
        set: function (list) {
          chosen.innerHTML = '';
          hidden.value = list
            .map(function (i) {
              return String(i.id);
            })
            .join(sep || ',');
          list.forEach(function (i) {
            addChip(String(i.id), i.name);
          });
        },
      };
      ids().forEach(function (v) {
        fetch('/api/v1' + lookup + encodeURIComponent(v), {
          credentials: 'same-origin',
        })
          .then(function (r) {
            return r.ok ? r.json() : null;
          })
          .then(function (d) {
            addChip(v, (d && d[labelKey]) || v);
          });
      });
      var close = function () {
        list.classList.add('hidden');
        input.setAttribute('aria-expanded', 'false');
        input.removeAttribute('aria-activedescendant');
        active = -1;
      };
      var choose = function (item) {
        var value = String(item.id);
        if (sep) {
          var now = ids();
          if (now.indexOf(value) < 0) {
            now.push(value);
            hidden.value = now.join(sep);
            addChip(value, item[labelKey]);
          }
        } else {
          hidden.value = value;
          chosen.innerHTML = '';
          addChip(value, item[labelKey]);
        }
        input.value = '';
        close();
      };
      var show = function () {
        list.innerHTML = '';
        items.forEach(function (item, i) {
          var li = document.createElement('li');
          li.id = id + '-' + i;
          li.setAttribute('role', 'option');
          li.className =
            'cursor-pointer px-3 py-2 text-white hover:bg-gray-600';
          li.textContent = item[labelKey];
          li.addEventListener('mousedown', function (e) {
            e.preventDefault();
            choose(item);
          });
          list.appendChild(li);
        });
        var open = items.length > 0;
        list.classList.toggle('hidden', !open);
        input.setAttribute('aria-expanded', open ? 'true' : 'false');
        live.textContent = open
          ? items.length + ''
          : document.documentElement.getAttribute('data-label-noresults') || '';
      };
      var mark = function () {
        Array.prototype.forEach.call(list.children, function (li, i) {
          var on = i === active;
          li.setAttribute('aria-selected', on ? 'true' : 'false');
          li.classList.toggle('bg-indigo-600', on);
        });
        if (active >= 0)
          input.setAttribute('aria-activedescendant', id + '-' + active);
      };
      var timer;
      input.addEventListener('input', function () {
        clearTimeout(timer);
        var q = input.value.trim();
        if (!q) {
          items = [];
          show();
          return;
        }
        timer = setTimeout(function () {
          fetch(
            '/api/v1' +
              source +
              '?' +
              param +
              '=' +
              encodeURIComponent(q) +
              (param === 'query' ? '&page=1' : ''),
            {
              credentials: 'same-origin',
            }
          )
            .then(function (r) {
              return r.ok ? r.json() : { results: [] };
            })
            .then(function (d) {
              items = (d.results || []).slice(0, 20);
              active = -1;
              show();
            });
        }, 300);
      });
      input.addEventListener('keydown', function (e) {
        if (e.key === 'ArrowDown' && items.length) {
          e.preventDefault();
          active = Math.min(items.length - 1, active + 1);
          mark();
        } else if (e.key === 'ArrowUp' && items.length) {
          e.preventDefault();
          active = Math.max(0, active - 1);
          mark();
        } else if (e.key === 'Enter' && active >= 0) {
          e.preventDefault();
          choose(items[active]);
        } else if (e.key === 'Escape') {
          close();
        }
      });
      input.addEventListener('blur', function () {
        setTimeout(close, 150);
      });
    });
  }

  // Panels that open from a button (<details>) close with their close
  // button or Escape, and the focus goes back to what opened them
  function wireDetails(root) {
    root.querySelectorAll('details').forEach(function (d) {
      var summary = d.querySelector('summary');
      d.querySelectorAll('[data-close-details]').forEach(function (c) {
        c.addEventListener('click', function (e) {
          e.preventDefault();
          d.open = false;
          if (summary) summary.focus();
        });
      });
      d.addEventListener('keydown', function (e) {
        if (e.key === 'Escape' && d.open) {
          d.open = false;
          if (summary) summary.focus();
        }
      });
      d.addEventListener('toggle', function () {
        if (!d.open) return;
        var first = d.querySelector(
          '[role=dialog] a, [role=dialog] input, [role=dialog] select, [role=dialog] button'
        );
        if (first) first.focus();
      });
    });
  }

  // Push notifications in this browser, as Seerr's ServiceWorkerSetup and
  // pushSubscriptionHelpers: the service worker is registered for anyone
  // signed in, and a subscription turned on here is checked on each visit
  var pushStore = {
    get: function () {
      try {
        return localStorage.getItem('pushNotificationsEnabled');
      } catch {
        return null;
      }
    },
    set: function (v) {
      try {
        localStorage.setItem('pushNotificationsEnabled', v);
      } catch {
        // Storage can be off; the setting is then only for this visit
      }
    },
  };
  function xsrf() {
    var m = document.cookie.match(/(?:^|;\s*)XSRF-TOKEN=([^;]*)/);
    return m ? decodeURIComponent(m[1]) : '';
  }
  function api(method, path, body) {
    var headers = { Accept: 'application/json' };
    var token = xsrf();
    if (token) headers['X-XSRF-TOKEN'] = token;
    if (body) headers['Content-Type'] = 'application/json';
    return fetch('/api/v1' + path, {
      method: method,
      credentials: 'same-origin',
      headers: headers,
      body: body ? JSON.stringify(body) : undefined,
    }).then(function (r) {
      if (!r.ok) throw new Error(String(r.status));
      return r.status === 204
        ? null
        : r.json().catch(function () {
            return null;
          });
    });
  }
  function keyBytes(base64String) {
    var padding = '='.repeat((4 - (base64String.length % 4)) % 4);
    var raw = atob(
      (base64String + padding).replace(/-/g, '+').replace(/_/g, '/')
    );
    var out = new Uint8Array(raw.length);
    for (var i = 0; i < raw.length; ++i) out[i] = raw.charCodeAt(i);
    return out;
  }
  var publicSettings = null;
  function settings() {
    if (!publicSettings) publicSettings = api('GET', '/settings/public');
    return publicSettings;
  }
  function pushReady() {
    return navigator.serviceWorker.ready.then(function (registration) {
      return registration.pushManager
        .getSubscription()
        .then(function (subscription) {
          return { registration: registration, subscription: subscription };
        });
    });
  }
  function verifyPush(userId) {
    return Promise.all([pushReady(), settings()])
      .then(function (both) {
        var subscription = both[0].subscription;
        var current = both[1];
        if (!subscription) return false;
        var key =
          subscription.options && subscription.options.applicationServerKey;
        if (!(key instanceof ArrayBuffer)) return false;
        if (
          new Uint8Array(key).toString() !==
          keyBytes(current.vapidPublic || '').toString()
        )
          return false;
        return api(
          'GET',
          '/user/' +
            userId +
            '/pushSubscription/' +
            encodeURIComponent(subscription.endpoint)
        ).then(function (data) {
          return !!data && data.endpoint === subscription.endpoint;
        });
      })
      .catch(function () {
        return false;
      });
  }
  function unsubscribePush(endpoint) {
    return pushReady().then(function (p) {
      if (!p.subscription) return null;
      var current = p.subscription.endpoint;
      if (!endpoint || endpoint === current) {
        return p.subscription.unsubscribe().then(function () {
          return current;
        });
      }
      return null;
    });
  }
  function subscribePush(current) {
    if (!current.enablePushRegistration) return Promise.resolve(false);
    return pushReady()
      .then(function (p) {
        return p.registration.pushManager.subscribe({
          userVisibleOnly: true,
          applicationServerKey: current.vapidPublic,
        });
      })
      .then(function (subscription) {
        var json = subscription.toJSON();
        if (!json.keys || !json.keys.p256dh || !json.keys.auth) return false;
        return api('POST', '/user/registerPushSubscription', {
          endpoint: json.endpoint,
          p256dh: json.keys.p256dh,
          auth: json.keys.auth,
          userAgent: navigator.userAgent,
        }).then(function () {
          return true;
        });
      });
  }
  function verifyAndResubscribe(userId) {
    return Promise.all([pushReady(), settings(), verifyPush(userId)]).then(
      function (all) {
        var subscription = all[0].subscription;
        var current = all[1];
        if (all[2]) return true;
        if (!current.enablePushRegistration) return false;
        // A subscription here that isn't this user's (or has old keys) goes first
        return (subscription ? unsubscribePush() : Promise.resolve(null)).then(
          function (oldEndpoint) {
            return subscribePush(current).then(function (ok) {
              if (oldEndpoint) {
                api(
                  'DELETE',
                  '/user/' +
                    userId +
                    '/pushSubscription/' +
                    encodeURIComponent(oldEndpoint)
                ).catch(function () {});
              }
              return ok;
            });
          }
        );
      }
    );
  }

  // The Enable / Disable button on the web push page of a user's settings,
  // and the device list under it: this browser's subscription comes first and
  // can't be deleted from there, as Seerr's DeviceItem
  function pushWorks() {
    return (
      'serviceWorker' in navigator &&
      'PushManager' in window &&
      !!document.body.getAttribute('data-user')
    );
  }
  function markThisDevice(root) {
    var list = root.querySelector('[data-devices]');
    if (!list || !pushWorks()) return;
    pushReady().then(function (p) {
      var mine = p.subscription ? p.subscription.endpoint : null;
      var rows = list.querySelectorAll('[data-endpoint]');
      rows.forEach(function (row) {
        var here = !!mine && row.getAttribute('data-endpoint') === mine;
        var active = row.querySelector('[data-active-subscription]');
        var del = row.querySelector('[data-delete-subscription]');
        if (active) active.classList.toggle('hidden', !here);
        if (del) del.classList.toggle('hidden', here);
        if (here && rows[0] !== row) list.insertBefore(row, rows[0]);
      });
    });
  }
  function wirePush(root) {
    markThisDevice(root);
    var button = root.querySelector('[data-webpush-toggle]');
    if (!button) return;
    var userId = button.getAttribute('data-webpush-toggle');
    var on = false;
    var busy = false;
    var show = function (value) {
      on = value;
      button.className = button.getAttribute(
        value ? 'data-class-on' : 'data-class-off'
      );
      button
        .querySelector('[data-webpush-icon-on]')
        .classList.toggle('hidden', !value);
      button
        .querySelector('[data-webpush-icon-off]')
        .classList.toggle('hidden', value);
      button.querySelector('[data-webpush-label]').textContent =
        button.getAttribute(value ? 'data-disable-text' : 'data-enable-text');
    };
    if (!pushWorks()) return;
    button.disabled = false;
    verifyPush(userId).then(function (value) {
      show(value);
      if (pushStore.get() === null) pushStore.set(value ? 'true' : 'false');
    });
    button.addEventListener('click', function () {
      if (busy) return;
      busy = true;
      var wasOn = on;
      var work;
      if (!wasOn) {
        work = verifyAndResubscribe(userId).then(function (ok) {
          if (!ok) throw new Error('Subscription failed');
          pushStore.set('true');
          show(true);
          toast('success', button.getAttribute('data-enabled-toast'));
        });
      } else {
        // Only this browser's subscription, and only when it is this user's:
        // another user of the same browser keeps theirs
        work = verifyPush(userId).then(function (owns) {
          return (owns ? unsubscribePush() : Promise.resolve(null)).then(
            function (endpoint) {
              pushStore.set('false');
              show(false);
              var gone =
                owns && endpoint
                  ? api(
                      'DELETE',
                      '/user/' +
                        userId +
                        '/pushSubscription/' +
                        encodeURIComponent(endpoint)
                    ).catch(function () {})
                  : Promise.resolve();
              return gone.then(function () {
                toast('success', button.getAttribute('data-disabled-toast'));
              });
            }
          );
        });
      }
      work
        .catch(function () {
          toast(
            'error',
            button.getAttribute(
              wasOn ? 'data-disable-error' : 'data-enable-error'
            )
          );
        })
        .then(function () {
          busy = false;
          // The device list shows the change
          return refresh(button);
        });
    });
  }

  // useDeepLinks: an iPad that says it is a Mac is only known here, by its
  // touch screen, so its Plex links become links to Plex's own app as the
  // server makes them for iPhones
  function wireDeepLinks(root) {
    if (
      !document.body.hasAttribute('data-plex') ||
      !/Mac/.test(navigator.userAgent) ||
      /iPad|iPhone|iPod/.test(navigator.userAgent) ||
      !(navigator.maxTouchPoints > 1)
    )
      return;
    root.querySelectorAll('a[href*="#!/server/"]').forEach(function (a) {
      var m = a
        .getAttribute('href')
        .match(/#!\/server\/([^/]+)\/details\?key=([^&]+)/);
      if (!m) return;
      a.setAttribute(
        'href',
        'plex://preplay/?metadataKey=' + m[2] + '&server=' + m[1]
      );
    });
  }

  function wire(root) {
    formatTimes(root);
    wireTips(root);
    wireMenus(root);
    wireShowMore(root);
    wireLazyPanels(root);
    wireClamp(root);
    wireDialogs(root);
    wireLiveSearch(root);
    wireNavigate(root);
    wireCommentForms(root);
    wirePermissions(root);
    wireSelections(root);
    wireRepeats(root);
    wireSettings(root);
    wireFaders(root);
    wireRefresh(root);
    wireDetails(root);
    wirePickers(root);
    wireSliders(root);
    wireAsyncForms(root);
    wireLoadMore(root);
    wirePush(root);
    wireDeepLinks(root);
  }

  ready(function () {
    wire(document);
    document.querySelectorAll('[data-toast]').forEach(function (t) {
      if (t.closest('template')) return;
      wireToast(t, t.getAttribute('data-toast'));
    });

    // A form that came back with problems: the first field with one gets the
    // focus, so it is read out with its message. Otherwise the field the page
    // asks for next, such as a list that a test has just filled.
    var problem = Array.prototype.filter.call(
      document.querySelectorAll('form [aria-invalid="true"]'),
      function (el) {
        return !el.disabled && el.getClientRects().length > 0;
      }
    )[0];
    var next =
      problem || document.querySelector('[data-focus]:not([disabled])');
    if (next) next.focus();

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

    // The service worker, for anyone signed in; a subscription turned on in
    // this browser is checked on each visit and made again when it went stale
    var pushUser = document.body.getAttribute('data-user');
    if ('serviceWorker' in navigator && pushUser) {
      navigator.serviceWorker
        .register('/sw.js')
        .then(function () {
          var enabled = pushStore.get() === 'true';
          if (
            enabled &&
            window.Notification &&
            Notification.permission !== 'granted'
          ) {
            // Permission was taken back in the browser
            pushStore.set('false');
            return;
          }
          if (!enabled || !pushWorks()) return;
          verifyAndResubscribe(pushUser).catch(function () {});
        })
        .catch(function () {});
    }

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
