/**
 * Stand-ins for the parts of Electron that the web page views use (the Glasshouse page's and the
 * link panel's) and the menu bar icon uses. They keep every listener and handler they are handed, so a test can fire an event
 * at them and read what the view did. Use it from a test as
 * `vi.mock('electron', async () => (await import('./electron-stand-in')).electron)`.
 */

type Listener = (...args: never[]) => unknown;

/** Listeners by event name, and a way to call them as Electron would. */
class Emitter {
  readonly listeners = new Map<string, Listener[]>();

  on = (name: string, listener: Listener): this => {
    this.listeners.set(name, [...(this.listeners.get(name) ?? []), listener]);
    return this;
  };

  /** Calls each listener of `name` with these arguments, and returns the event they were given. */
  fire(name: string, ...args: unknown[]): unknown[] {
    for (const listener of this.listeners.get(name) ?? []) {
      (listener as (...args: unknown[]) => unknown)(...args);
    }
    return args;
  }
}

/** An event whose `preventDefault` is recorded. */
export function standInEvent(fields: Record<string, unknown> = {}) {
  const event = {
    ...fields,
    defaultPrevented: false,
    preventDefault: () => {
      event.defaultPrevented = true;
    },
  };
  return event;
}

export class StandInSession extends Emitter {
  userAgent = 'Mozilla/5.0 Chrome/1.0 Electron/1.0 app/1.0.0';
  permissionRequest:
    | ((contents: unknown, permission: string, grant: (on: boolean) => void) => void)
    | null = null;
  permissionCheck: ((contents: unknown, permission: string) => boolean) | null = null;
  devicePermission: (() => boolean) | null = null;
  /** The listener of the page's own requests, as the panel set it. */
  sendHeaders:
    | ((details: { resourceType: string; method: string; webContentsId?: number }) => void)
    | null = null;
  readonly webRequest = {
    onHeadersReceived: () => undefined,
    onSendHeaders: (_filter: unknown, listener: StandInSession['sendHeaders']) => {
      this.sendHeaders = listener;
    },
  };

  constructor(readonly partition: string) {
    super();
  }

  getUserAgent = () => this.userAgent;
  setUserAgent = (agent: string) => {
    this.userAgent = agent;
  };
  setPermissionRequestHandler = (handler: StandInSession['permissionRequest']) => {
    this.permissionRequest = handler;
  };
  setPermissionCheckHandler = (handler: StandInSession['permissionCheck']) => {
    this.permissionCheck = handler;
  };
  setDevicePermissionHandler = (handler: StandInSession['devicePermission']) => {
    this.devicePermission = handler;
  };

  /** The page makes a request of its own, as Chromium reports it to the session; `from` is the page's id. */
  request(method: string, resourceType = 'mainFrame', from?: number): void {
    this.sendHeaders?.({
      resourceType,
      method,
      ...(from === undefined ? {} : { webContentsId: from }),
    });
  }

  /** What the page is told when it asks for `permission`. */
  ask(permission: string): boolean | undefined {
    let granted: boolean | undefined;
    this.permissionRequest?.(null, permission, (on) => {
      granted = on;
    });
    return granted;
  }
}

/** The DevTools protocol of a page: the commands it was sent, and a way for the page to call a binding. */
export class StandInDebugger extends Emitter {
  attached = false;
  /** `true`: another debugger is on the page already, and `attach` throws as Electron's does. */
  busy = false;
  readonly commands: { readonly method: string; readonly params: unknown }[] = [];

  attach = () => {
    if (this.busy) {
      throw new Error('Another debugger is already attached to this WebContents.');
    }
    this.attached = true;
  };
  sendCommand = (method: string, params?: unknown) => {
    this.commands.push({ method, params });
    return Promise.resolve({});
  };

  /** The page calls the binding `name` with `payload`. */
  callBinding(name: string, payload: string): void {
    this.fire('message', standInEvent(), 'Runtime.bindingCalled', { name, payload });
  }
}

/** The page of a view: what it was told to load, and the address it is on once it navigated. */
export class StandInContents extends Emitter {
  /** Each page of a run has an id of its own, as Electron's contents have. */
  readonly id = ++made.contents;
  readonly loaded: string[] = [];
  url = '';
  title = '';
  loading = false;
  closed = false;
  windowOpen: ((details: { url: string }) => { action: string }) | null = null;
  readonly debugger = new StandInDebugger();

  /** `false` once the page was told not to slow down in the background. */
  throttling = true;

  setUserAgent = () => undefined;
  setBackgroundThrottling = (on: boolean) => {
    this.throttling = on;
  };
  setWindowOpenHandler = (handler: StandInContents['windowOpen']) => {
    this.windowOpen = handler;
  };
  getURL = () => this.url;
  getTitle = () => this.title;
  isLoading = () => this.loading;
  readonly navigationHistory = {
    back: 0,
    forward: 0,
    canGoBack: () => false,
    canGoForward: () => false,
    goBack: () => {
      this.navigationHistory.back += 1;
    },
    goForward: () => {
      this.navigationHistory.forward += 1;
    },
  };
  loadURL = (address: string) => {
    this.loaded.push(address);
    return Promise.resolve();
  };
  reload = () => undefined;
  close = () => {
    this.closed = true;
  };

  /** The page arrives at `url`, as Chromium reports a finished navigation. */
  navigate(url: string): void {
    this.url = url;
    this.fire('did-navigate', standInEvent(), url);
  }
}

export class StandInView {
  readonly webContents = new StandInContents();
  readonly visible: boolean[] = [];
  bounds: unknown = null;

  constructor(readonly options: unknown) {
    made.views.push(this);
  }

  setBounds = (bounds: unknown) => {
    this.bounds = bounds;
  };
  setVisible = (on: boolean) => {
    this.visible.push(on);
  };
}

/** Everything the stand-ins made, for a test to read; `reset` empties it between tests. */
export const made = {
  contents: 0,
  views: [] as StandInView[],
  sessions: new Map<string, StandInSession>(),
  app: new Emitter(),
  /** The answer the next question about leaving a page gets: 0 leaves, 1 stays. */
  leaveAnswer: 0,
  questions: 0,
  /** The button that the next question with several buttons gets, and the questions asked so far. */
  button: 0,
  asked: [] as { readonly window: unknown; readonly options: Record<string, unknown> }[],
  trays: [] as StandInTray[],
  reset(): void {
    made.contents = 0;
    made.views.length = 0;
    made.sessions.clear();
    made.app.listeners.clear();
    made.leaveAnswer = 0;
    made.questions = 0;
    made.button = 0;
    made.asked.length = 0;
    made.trays.length = 0;
  },
};

/** A window that records what is added to it, what it is told, and its own listeners. */
export function standInWindow(channel: string) {
  const children: unknown[] = [];
  const sent: unknown[] = [];
  const protection: boolean[] = [];
  const events = new Emitter();
  let destroyed = false;
  const window = {
    zoom: 1,
    setContentProtection: (on: boolean) => protection.push(on),
    isDestroyed: () => destroyed,
    on: events.on,
    webContents: {
      on: () => undefined,
      getZoomFactor: () => window.zoom,
      send: (name: string, state: unknown) => {
        if (name === channel) {
          sent.push(state);
        }
      },
    },
    contentView: {
      children,
      addChildView: (view: unknown) => children.push(view),
      removeChildView: (view: unknown) => children.splice(children.indexOf(view), 1),
    },
  };
  const close = (): void => {
    destroyed = true;
    events.fire('closed');
  };
  return { window, children, sent, protection, close };
}

/** An image as the tray view makes it: its representations by scale, and whether it is a template. */
export class StandInImage {
  readonly dataUrls = new Map<number, string>();
  template = false;

  addRepresentation({ scaleFactor, dataURL }: { scaleFactor: number; dataURL: string }): void {
    this.dataUrls.set(scaleFactor, dataURL);
  }

  setTemplateImage(on: boolean): void {
    this.template = on;
  }
}

/** A menu item as `Menu.buildFromTemplate` is handed it. */
export interface StandInMenuItem {
  readonly label?: string;
  readonly type?: string;
  readonly enabled?: boolean;
  readonly click?: () => void;
  readonly submenu?: StandInMenuItem[];
}

/** A tray icon: its image, its tooltip and its menu, which is the template it was built from. */
export class StandInTray {
  tooltip = '';
  menu: StandInMenuItem[] = [];
  menuCloses = 0;

  closeContextMenu(): void {
    this.menuCloses++;
  }
  destroyed = false;

  constructor(public image: StandInImage) {
    made.trays.push(this);
  }

  setImage(image: StandInImage): void {
    this.image = image;
  }

  setToolTip(tooltip: string): void {
    this.tooltip = tooltip;
  }

  setContextMenu(menu: StandInMenuItem[]): void {
    this.menu = menu;
  }

  destroy(): void {
    this.destroyed = true;
  }
}

export const electron = {
  app: { getVersion: () => '1.0.0', on: made.app.on },
  session: {
    fromPartition: (name: string) => {
      const ses = made.sessions.get(name) ?? new StandInSession(name);
      made.sessions.set(name, ses);
      return ses;
    },
  },
  dialog: {
    showMessageBoxSync: () => {
      made.questions += 1;
      return made.leaveAnswer;
    },
    showMessageBox: (window: unknown, options: Record<string, unknown>) => {
      made.asked.push({ window, options });
      return Promise.resolve({ response: made.button, checkboxChecked: false });
    },
  },
  clipboard: { read: () => Promise.resolve([]), clear: () => undefined },
  ClipboardItem: class {},
  WebContentsView: StandInView,
  Tray: StandInTray,
  Menu: { buildFromTemplate: (template: StandInMenuItem[]) => template },
  nativeImage: { createEmpty: () => new StandInImage() },
};
