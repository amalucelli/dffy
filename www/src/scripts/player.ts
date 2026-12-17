// Moves a Terminal mock between its captured frames. A frame's real dffy key
// moves to it while the window has focus, so typing on the page never jumps a
// mock, and the steps under it are buttons for touch and pointer.
import { linesHtml } from '../lib/cells';
import type { Frame, Scene } from '../lib/mock';

const scenes = new Map<string, Promise<Scene>>();
const phone = matchMedia('(max-width: 640px)');
const still = matchMedia('(prefers-reduced-motion: reduce)');

const html = (frame: Frame) => linesHtml(frame.lines);

// dffy's key names, from a browser key event.
function keyName(e: KeyboardEvent): string {
  const names: Record<string, string> = {
    ' ': 'space',
    Enter: 'enter',
    Escape: 'esc',
    Tab: 'tab',
    Backspace: 'backspace',
    ArrowUp: 'up',
    ArrowDown: 'down',
    ArrowLeft: 'left',
    ArrowRight: 'right',
    PageUp: 'page_up',
    PageDown: 'page_down',
    Home: 'home',
    End: 'end',
  };
  let key = names[e.key] ?? e.key;
  if (key === 'tab' && e.shiftKey) key = 'shift+tab';
  if (e.altKey) key = `alt+${key}`;
  if (e.ctrlKey) key = `ctrl+${key}`;
  return key;
}

export function mount(root: HTMLElement) {
  if (root.dataset.mounted) return;
  root.dataset.mounted = '1';
  const name = root.dataset.scene!;
  const count = Number(root.dataset.count);
  const win = root.querySelector<HTMLElement>('.window')!;
  const wide = root.querySelector<HTMLElement>('.wide pre')!;
  const small = root.querySelector<HTMLElement>('.phone pre')!;
  const keycast = root.querySelector<HTMLElement>('.keycast')!;
  const live = root.querySelector<HTMLElement>('.live')!;
  const buttons = [...root.querySelectorAll<HTMLButtonElement>('.steps button')];
  let index = Number(root.dataset.start);
  let data: Scene | undefined;
  let castTimer = 0;

  const load = () => {
    if (!scenes.has(name)) scenes.set(name, fetch(`/mocks/${name}.json`).then((r) => r.json()));
    return scenes.get(name)!.then((scene) => (data = scene));
  };

  const caption = root.querySelector<HTMLElement>('.controls .caption');
  const next = root.querySelector<HTMLButtonElement>('.controls .next');

  // The steps' buttons carry each frame's key and caption, so the control
  // needs nothing fetched to say what's next.
  const mark = () => {
    buttons.forEach((b, i) => {
      if (i === index) b.setAttribute('aria-current', 'step');
      else b.removeAttribute('aria-current');
    });
    if (caption) caption.textContent = buttons[index]?.getAttribute('aria-label') ?? '';
    if (next) {
      const last = index === count - 1;
      next.classList.toggle('again', last);
      next.querySelector('kbd')!.textContent = last ? '' : buttons[index + 1].textContent!.trim();
      next.setAttribute('aria-label', last ? 'Start again' : `Next: ${buttons[index + 1].getAttribute('aria-label')}`);
    }
  };

  next?.addEventListener('click', () => {
    const to = index === count - 1 ? 0 : index + 1;
    show(to, to ? buttons[to].textContent!.trim() : undefined);
  });

  const show = async (i: number, key?: string) => {
    if (!data) await load();
    index = i;
    // The phone layout can drop a step the wide one has, so its frame is the
    // last one up to this step's key.
    const pickPhone = () => {
      const frames = data!.phone.frames;
      if (frames.length === data!.wide.frames.length) return frames[i];
      const keys = data!.wide.frames.slice(0, i + 1).map((f) => f.key);
      for (let k = keys.length - 1; k >= 0; k--) {
        const at = frames.findIndex((f, n) => n <= k && f.key === keys[k]);
        if (at >= 0) return frames[at];
      }
      return frames[0];
    };
    // Only the visible variant is redrawn; the other catches up on a resize.
    const pre = phone.matches ? small : wide;
    // A copy of the old frame fades out over the new one, so the cells that
    // stay the same don't flicker.
    if (!still.matches) {
      pre.parentElement!.querySelectorAll('.ghost').forEach((g) => g.remove());
      const ghost = pre.cloneNode(true) as HTMLElement;
      ghost.classList.add('ghost');
      ghost.addEventListener('animationend', () => ghost.remove());
      pre.after(ghost);
    }
    pre.innerHTML = html(phone.matches ? pickPhone() : data!.wide.frames[i]);
    root.dataset.drawn = phone.matches ? 'phone' : 'wide';
    mark();
    // Playing by itself, the scene would announce a caption every few seconds.
    if (!root.hasAttribute('data-playing')) live.textContent = data!.wide.frames[i].caption;
    if (key) {
      keycast.textContent = key;
      keycast.classList.add('on');
      clearTimeout(castTimer);
      castTimer = window.setTimeout(() => keycast.classList.remove('on'), 900);
    }
  };

  phone.addEventListener('change', () => {
    if (data && root.dataset.drawn !== (phone.matches ? 'phone' : 'wide')) show(index);
  });

  if (count > 1) {
    new IntersectionObserver(
      (entries, observer) => {
        if (entries.some((e) => e.isIntersecting)) {
          load();
          observer.disconnect();
        }
      },
      { rootMargin: '600px' },
    ).observe(root);
  }

  // The ring's animation is the clock: each lap moves to the next frame, and
  // it only runs while playing and in view. Playing starts on its own except
  // under reduced motion; a step, the next button or a key pauses it, and a
  // click on the screen, which only focuses or enlarges it, doesn't.
  const play = root.querySelector<HTMLButtonElement>('.controls .play');
  if (play) {
    const playing = (on: boolean) => {
      root.toggleAttribute('data-playing', on);
      play.setAttribute('aria-label', on ? 'Pause' : 'Play');
    };
    play.querySelector('.lap')!.addEventListener('animationiteration', () => {
      const to = (index + 1) % count;
      show(to, to ? buttons[to].textContent!.trim() : undefined);
    });
    play.addEventListener('click', () => playing(!root.hasAttribute('data-playing')));
    play.parentElement!.addEventListener(
      'click',
      (e) => {
        if (!play.contains(e.target as Node)) playing(false);
      },
      { capture: true },
    );
    win.addEventListener('keydown', () => playing(false), { capture: true });
    new IntersectionObserver(([entry]) => root.toggleAttribute('data-inview', entry.isIntersecting)).observe(root);
    playing(!still.matches);
  }

  mark();

  win.addEventListener('keydown', async (e) => {
    if (e.metaKey || count < 2) return;
    if (!data) await load();
    const key = keyName(e);
    const frames = data!.wide.frames;
    // The next frame with this key, else the first: a scene can press a key twice.
    let target = frames.findIndex((f, i) => i > index && f.key === key);
    if (target < 0) target = frames.findIndex((f) => f.key === key);
    if (target < 0) return;
    e.preventDefault();
    show(target, key);
  });

  // Expanding moves the window into a modal dialog, which keeps its focus and
  // keys, and back where it was on close; the figure keeps its height meanwhile.
  const dialog = root.querySelector<HTMLDialogElement>('dialog.zoom');
  const expand = root.querySelector<HTMLButtonElement>('.expand');
  if (dialog && expand) {
    const home = win.parentElement!;
    const open = () => {
      home.style.minHeight = `${home.offsetHeight}px`;
      dialog.append(win);
      win.classList.add('zoomed');
      dialog.showModal();
      win.focus({ preventScroll: true });
    };
    dialog.addEventListener('close', () => {
      home.prepend(win);
      home.style.minHeight = '';
      win.classList.remove('zoomed');
    });
    // A click on the backdrop lands on the dialog itself.
    dialog.addEventListener('click', (e) => {
      if (e.target === dialog) dialog.close();
    });
    expand.addEventListener('click', (e) => {
      e.stopPropagation();
      if (dialog.open) dialog.close();
      else open();
    });
    if (root.classList.contains('small')) {
      win.addEventListener('click', () => {
        if (!dialog.open) open();
      });
    }
  }

  buttons.forEach((b, i) => b.addEventListener('click', () => show(i, i ? b.textContent!.trim() : undefined)));
}
