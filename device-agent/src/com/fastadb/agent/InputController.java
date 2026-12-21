/**
 * [INPUT]: depends on UiAutomatorBridge, android.view.MotionEvent, android.view.KeyEvent, android.view.KeyCharacterMap, android.os.SystemClock, reflection for InputManager/IClipboard
 * [OUTPUT]: provides InputController supporting tap, doubleTap, longPress, swipe, keyEvent, and Unicode typeText
 * [POS]: input injection subsystem within device-agent; called by Main for action commands and batched act steps
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import android.app.UiAutomation;
import android.content.ClipData;
import android.os.Bundle;
import android.os.IBinder;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;

import java.lang.reflect.Method;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;

public final class InputController {
    private static final int INJECT_MODE_ASYNC = 0;
    private static final int INJECT_MODE_WAIT_FOR_RESULT = 2;
    private static final int KEYCODE_PASTE = 279;

    private static final Map<String, Integer> KEY_MAP = new HashMap<>();

    static {
        KEY_MAP.put("unknown", KeyEvent.KEYCODE_UNKNOWN);
        KEY_MAP.put("home", KeyEvent.KEYCODE_HOME);
        KEY_MAP.put("back", KeyEvent.KEYCODE_BACK);
        KEY_MAP.put("recent", KeyEvent.KEYCODE_APP_SWITCH);
        KEY_MAP.put("recents", KeyEvent.KEYCODE_APP_SWITCH);
        KEY_MAP.put("app_switch", KeyEvent.KEYCODE_APP_SWITCH);
        KEY_MAP.put("menu", KeyEvent.KEYCODE_MENU);
        KEY_MAP.put("enter", KeyEvent.KEYCODE_ENTER);
        KEY_MAP.put("return", KeyEvent.KEYCODE_ENTER);
        KEY_MAP.put("tab", KeyEvent.KEYCODE_TAB);
        KEY_MAP.put("space", KeyEvent.KEYCODE_SPACE);
        KEY_MAP.put("delete", KeyEvent.KEYCODE_DEL);
        KEY_MAP.put("del", KeyEvent.KEYCODE_DEL);
        KEY_MAP.put("backspace", KeyEvent.KEYCODE_DEL);
        KEY_MAP.put("forward_delete", KeyEvent.KEYCODE_FORWARD_DEL);
        KEY_MAP.put("escape", KeyEvent.KEYCODE_ESCAPE);
        KEY_MAP.put("esc", KeyEvent.KEYCODE_ESCAPE);
        KEY_MAP.put("power", KeyEvent.KEYCODE_POWER);
        KEY_MAP.put("volume_up", KeyEvent.KEYCODE_VOLUME_UP);
        KEY_MAP.put("volume_down", KeyEvent.KEYCODE_VOLUME_DOWN);
        KEY_MAP.put("mute", KeyEvent.KEYCODE_VOLUME_MUTE);
        KEY_MAP.put("up", KeyEvent.KEYCODE_DPAD_UP);
        KEY_MAP.put("down", KeyEvent.KEYCODE_DPAD_DOWN);
        KEY_MAP.put("left", KeyEvent.KEYCODE_DPAD_LEFT);
        KEY_MAP.put("right", KeyEvent.KEYCODE_DPAD_RIGHT);
        KEY_MAP.put("center", KeyEvent.KEYCODE_DPAD_CENTER);
        KEY_MAP.put("search", KeyEvent.KEYCODE_SEARCH);
        KEY_MAP.put("camera", KeyEvent.KEYCODE_CAMERA);
        KEY_MAP.put("cut", KeyEvent.KEYCODE_CUT);
        KEY_MAP.put("copy", KeyEvent.KEYCODE_COPY);
        KEY_MAP.put("paste", KEYCODE_PASTE);
        KEY_MAP.put("wake", KeyEvent.KEYCODE_WAKEUP);
        KEY_MAP.put("sleep", KeyEvent.KEYCODE_SLEEP);
        KEY_MAP.put("page_up", KeyEvent.KEYCODE_PAGE_UP);
        KEY_MAP.put("page_down", KeyEvent.KEYCODE_PAGE_DOWN);
        KEY_MAP.put("move_home", KeyEvent.KEYCODE_MOVE_HOME);
        KEY_MAP.put("move_end", KeyEvent.KEYCODE_MOVE_END);
        KEY_MAP.put("select_all", -1);
    }

    private final UiAutomatorBridge bridge;
    private Object inputManagerInstance;
    private Method injectMethod;

    public InputController(UiAutomatorBridge bridge) {
        this.bridge = bridge;
        resolveInputManager();
    }

    private void resolveInputManager() {
        String[] candidates = new String[]{
                "android.hardware.input.InputManagerGlobal",
                "android.hardware.input.InputManager"
        };
        for (String className : candidates) {
            try {
                Class<?> cls = Class.forName(className);
                Method getInstance = cls.getMethod("getInstance");
                Object instance = getInstance.invoke(null);
                Method inject = cls.getMethod("injectInputEvent", InputEvent.class, int.class);
                this.inputManagerInstance = instance;
                this.injectMethod = inject;
                return;
            } catch (Throwable ignored) {
                // Thu class tiep theo
            }
        }
    }

    private boolean injectEvent(InputEvent event, boolean sync) {
        if (this.inputManagerInstance != null && this.injectMethod != null) {
            try {
                int mode = sync ? INJECT_MODE_WAIT_FOR_RESULT : INJECT_MODE_ASYNC;
                Object result = this.injectMethod.invoke(this.inputManagerInstance, event, mode);
                return result instanceof Boolean && (Boolean) result;
            } catch (Throwable ignored) {
                // Fallback xuong UiAutomation
            }
        }
        UiAutomation uia = this.bridge.getUiAutomation();
        if (uia != null) {
            return uia.injectInputEvent(event, sync);
        }
        return false;
    }

    // --- Cham man hinh (tap / double tap / long press) ---
    public boolean tap(float x, float y, long durationMs) {
        long downTime = SystemClock.uptimeMillis();
        MotionEvent down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, x, y, 1.0f, 1.0f, 0, 1.0f, 1.0f, 0, 0);
        down.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        boolean ok = injectEvent(down, true);
        down.recycle();

        if (durationMs > 0) {
            SystemClock.sleep(durationMs);
        }
        long upTime = SystemClock.uptimeMillis();
        MotionEvent up = MotionEvent.obtain(downTime, upTime, MotionEvent.ACTION_UP, x, y, 1.0f, 1.0f, 0, 1.0f, 1.0f, 0, 0);
        up.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        boolean okUp = injectEvent(up, true);
        up.recycle();
        return ok && okUp;
    }

    public boolean doubleTap(float x, float y, long intervalMs) {
        boolean first = tap(x, y, 0);
        SystemClock.sleep(intervalMs > 0 ? intervalMs : 80);
        boolean second = tap(x, y, 0);
        return first && second;
    }

    public boolean longPress(float x, float y, long durationMs) {
        return tap(x, y, durationMs > 0 ? durationMs : 600);
    }

    // --- Vuot man hinh voi interpolation muot ---
    public boolean swipe(float x1, float y1, float x2, float y2, long durationMs, int steps) {
        long dur = durationMs > 0 ? durationMs : 250;
        int numSteps = steps > 0 ? steps : Math.max(4, (int) (dur / 16));
        long downTime = SystemClock.uptimeMillis();

        MotionEvent down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, x1, y1, 1.0f, 1.0f, 0, 1.0f, 1.0f, 0, 0);
        down.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        boolean ok = injectEvent(down, true);
        down.recycle();

        long stepDelay = Math.max(1, dur / numSteps);
        for (int i = 1; i <= numSteps; i++) {
            long targetTime = downTime + (dur * i) / numSteps;
            long now = SystemClock.uptimeMillis();
            if (targetTime > now) {
                SystemClock.sleep(targetTime - now);
            } else {
                SystemClock.sleep(stepDelay > 4 ? 1 : 0);
            }
            float t = (float) i / (float) numSteps;
            float cx = x1 + (x2 - x1) * t;
            float cy = y1 + (y2 - y1) * t;
            long eventTime = SystemClock.uptimeMillis();
            MotionEvent move = MotionEvent.obtain(downTime, eventTime, MotionEvent.ACTION_MOVE, cx, cy, 1.0f, 1.0f, 0, 1.0f, 1.0f, 0, 0);
            move.setSource(InputDevice.SOURCE_TOUCHSCREEN);
            ok = injectEvent(move, true) && ok;
            move.recycle();
        }

        long upTime = SystemClock.uptimeMillis();
        MotionEvent up = MotionEvent.obtain(downTime, upTime, MotionEvent.ACTION_UP, x2, y2, 1.0f, 1.0f, 0, 1.0f, 1.0f, 0, 0);
        up.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        ok = injectEvent(up, true) && ok;
        up.recycle();
        return ok;
    }

    // --- Gui phim theo ten hoac keycode so ---
    public boolean keyEvent(String keyOrCode, int metaState, boolean longPress) {
        int keyCode = resolveKeyCode(keyOrCode);
        if (keyCode == -1) {
            return injectKeyCode(KeyEvent.KEYCODE_A, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON, false);
        }
        return injectKeyCode(keyCode, metaState, longPress);
    }

    public int resolveKeyCode(String keyOrCode) {
        if (keyOrCode == null || keyOrCode.isEmpty()) {
            throw new IllegalArgumentException("Empty key code");
        }
        String normalized = keyOrCode.trim().toLowerCase(Locale.ROOT);
        Integer mapped = KEY_MAP.get(normalized);
        if (mapped != null) {
            return mapped;
        }
        if (normalized.startsWith("keycode_")) {
            int code = KeyEvent.keyCodeFromString(normalized.toUpperCase(Locale.ROOT));
            if (code != KeyEvent.KEYCODE_UNKNOWN || normalized.equals("keycode_unknown")) {
                return code;
            }
        }
        try {
            return Integer.parseInt(normalized);
        } catch (NumberFormatException ignored) {
            int code = KeyEvent.keyCodeFromString("KEYCODE_" + normalized.toUpperCase(Locale.ROOT));
            if (code != KeyEvent.KEYCODE_UNKNOWN) {
                return code;
            }
            throw new IllegalArgumentException("Unknown key: " + keyOrCode);
        }
    }

    private boolean injectKeyCode(int keyCode, int metaState, boolean longPress) {
        long downTime = SystemClock.uptimeMillis();
        KeyEvent down = new KeyEvent(downTime, downTime, KeyEvent.ACTION_DOWN, keyCode, 0, metaState,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, KeyEvent.FLAG_FROM_SYSTEM, InputDevice.SOURCE_KEYBOARD);
        boolean ok = injectEvent(down, true);

        if (longPress) {
            SystemClock.sleep(550);
            KeyEvent repeat = new KeyEvent(downTime, SystemClock.uptimeMillis(), KeyEvent.ACTION_DOWN, keyCode, 1,
                    metaState, KeyCharacterMap.VIRTUAL_KEYBOARD, 0,
                    KeyEvent.FLAG_FROM_SYSTEM | KeyEvent.FLAG_LONG_PRESS, InputDevice.SOURCE_KEYBOARD);
            injectEvent(repeat, true);
        }

        long upTime = SystemClock.uptimeMillis();
        KeyEvent up = new KeyEvent(downTime, upTime, KeyEvent.ACTION_UP, keyCode, 0, metaState,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, KeyEvent.FLAG_FROM_SYSTEM, InputDevice.SOURCE_KEYBOARD);
        ok = injectEvent(up, true) && ok;
        return ok;
    }

    // --- Nhap chuoi van ban (ho tro tieng Viet / Unicode / Emoji) ---
    public String typeText(String text, boolean clearFirst) {
        if (text == null) {
            return "none";
        }
        // Chien luoc 1: Accessibility ACTION_SET_TEXT tren o input dang focus (nhanh nhat, 100% Unicode)
        UiAutomation uia = this.bridge.getUiAutomation();
        if (uia != null) {
            AccessibilityNodeInfo focused = null;
            try {
                focused = uia.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
                if (focused != null && focused.isEditable()) {
                    CharSequence nextText = text;
                    if (!clearFirst && focused.getText() != null) {
                        nextText = focused.getText().toString() + text;
                    }
                    Bundle args = new Bundle();
                    args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, nextText);
                    if (focused.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) {
                        return "accessibility";
                    }
                }
            } catch (Throwable ignored) {
                // Tiep tuc voi chien luoc fallback
            } finally {
                if (focused != null) {
                    focused.recycle();
                }
            }
        }

        // Chien luoc 2: KeyCharacterMap cho chuoi ASCII thuan (hoat dong ca voi game/WebView)
        if (isPureAscii(text)) {
            if (clearFirst) {
                injectKeyCode(KeyEvent.KEYCODE_A, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON, false);
                injectKeyCode(KeyEvent.KEYCODE_DEL, 0, false);
            }
            KeyCharacterMap kcm = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
            KeyEvent[] events = kcm.getEvents(text.toCharArray());
            if (events != null && events.length > 0) {
                boolean allOk = true;
                for (KeyEvent event : events) {
                    allOk = injectEvent(event, true) && allOk;
                }
                if (allOk) {
                    return "key_events";
                }
            }
        }

        // Chien luoc 3: Set clipboard bang IClipboard reflection + KEYCODE_PASTE
        if (setClipboardText(text)) {
            if (clearFirst) {
                injectKeyCode(KeyEvent.KEYCODE_A, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON, false);
                injectKeyCode(KeyEvent.KEYCODE_DEL, 0, false);
            }
            injectKeyCode(KEYCODE_PASTE, 0, false);
            return "clipboard";
        }
        return "failed";
    }

    private static boolean isPureAscii(String s) {
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c < 32 || c > 126) {
                return false;
            }
        }
        return true;
    }

    private static boolean setClipboardText(String text) {
        try {
            Class<?> smClass = Class.forName("android.os.ServiceManager");
            Method getService = smClass.getMethod("getService", String.class);
            IBinder binder = (IBinder) getService.invoke(null, "clipboard");
            if (binder == null) {
                return false;
            }
            Class<?> stubClass = Class.forName("android.content.IClipboard$Stub");
            Method asInterface = stubClass.getMethod("asInterface", IBinder.class);
            Object clipboard = asInterface.invoke(null, binder);
            if (clipboard == null) {
                return false;
            }
            ClipData clip = ClipData.newPlainText("fast-adb", text);
            for (Method m : clipboard.getClass().getMethods()) {
                if (!m.getName().equals("setPrimaryClip")) {
                    continue;
                }
                Class<?>[] p = m.getParameterTypes();
                if (p.length == 2) {
                    m.invoke(clipboard, clip, "com.android.shell");
                    return true;
                } else if (p.length == 3) {
                    m.invoke(clipboard, clip, "com.android.shell", 0);
                    return true;
                } else if (p.length == 4) {
                    m.invoke(clipboard, clip, "com.android.shell", null, 0);
                    return true;
                }
            }
        } catch (Throwable ignored) {
        }
        return false;
    }
}
