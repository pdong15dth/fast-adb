/**
 * [INPUT]: depends on android.app.UiAutomation, android.accessibilityservice.AccessibilityServiceInfo, android.os.HandlerThread, reflection for hidden Android APIs
 * [OUTPUT]: provides UiAutomatorBridge owning a connected UiAutomation instance and display metrics reader
 * [POS]: runtime bridge within device-agent; consumed by InputController, ScreenCapture, and UiTreeDumper
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.os.Build;
import android.os.HandlerThread;
import android.os.Looper;

import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

public final class UiAutomatorBridge {
    private static final int FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES = 1;

    private final HandlerThread handlerThread;
    private UiAutomation uiAutomation;
    private String lastError;

    public UiAutomatorBridge() {
        exemptHiddenApis();
        this.handlerThread = new HandlerThread("fast-adb-uia");
        this.handlerThread.start();
        connectUiAutomation(this.handlerThread.getLooper());
    }

    // --- Mo khoa hidden API tren Android 9+ bang VMRuntime reflection ---
    private static void exemptHiddenApis() {
        try {
            Class<?> vmRuntimeClass = Class.forName("dalvik.system.VMRuntime");
            Method getRuntime = vmRuntimeClass.getDeclaredMethod("getRuntime");
            Object vmRuntime = getRuntime.invoke(null);
            Method setExemptions = vmRuntimeClass.getDeclaredMethod("setHiddenApiExemptions", String[].class);
            setExemptions.invoke(vmRuntime, (Object) new String[]{"L"});
        } catch (Throwable ignored) {
            // Mot so ban ROM/API 26 khong co method nay
        }
    }

    private void connectUiAutomation(Looper looper) {
        try {
            Class<?> connClass = Class.forName("android.app.UiAutomationConnection");
            Constructor<?> connCtor = connClass.getDeclaredConstructor();
            connCtor.setAccessible(true);
            Object connection = connCtor.newInstance();

            Class<?> iConnClass = Class.forName("android.app.IUiAutomationConnection");
            UiAutomation automation = null;

            // API 28-34+ dung (Looper, IUiAutomationConnection)
            try {
                Constructor<UiAutomation> ctor = UiAutomation.class.getDeclaredConstructor(Looper.class, iConnClass);
                ctor.setAccessible(true);
                automation = ctor.newInstance(looper, connection);
            } catch (NoSuchMethodException e) {
                // Fallback cho mot so bien the Android moi/cu
                for (Constructor<?> ctor : UiAutomation.class.getDeclaredConstructors()) {
                    Class<?>[] params = ctor.getParameterTypes();
                    if (params.length == 2 && iConnClass.isAssignableFrom(params[1])) {
                        ctor.setAccessible(true);
                        if (params[0] == Looper.class) {
                            automation = (UiAutomation) ctor.newInstance(looper, connection);
                            break;
                        }
                    }
                }
            }

            if (automation == null) {
                this.lastError = "No matching UiAutomation constructor found";
                return;
            }

            try {
                Method connectFlags = UiAutomation.class.getMethod("connect", int.class);
                connectFlags.invoke(automation, FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
            } catch (Throwable ignored) {
                Method connectDefault = UiAutomation.class.getMethod("connect");
                connectDefault.invoke(automation);
            }

            try {
                AccessibilityServiceInfo info = automation.getServiceInfo();
                if (info != null) {
                    info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                            | AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS
                            | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS;
                    automation.setServiceInfo(info);
                }
            } catch (Throwable ignored) {
                // Tiep tuc voi cau hinh mac dinh neu ROM khong cho setServiceInfo
            }

            this.uiAutomation = automation;
            this.lastError = null;
        } catch (Throwable t) {
            this.lastError = t.getClass().getSimpleName() + ": " + t.getMessage();
            this.uiAutomation = null;
        }
    }

    public UiAutomation getUiAutomation() {
        return this.uiAutomation;
    }

    public boolean isConnected() {
        return this.uiAutomation != null;
    }

    public String getLastError() {
        return this.lastError;
    }

    // --- Doc kich thuoc logic [width, height, rotation] cua man hinh chinh ---
    public int[] getDisplayDimensions() {
        try {
            Class<?> dmgClass = Class.forName("android.hardware.display.DisplayManagerGlobal");
            Method getInstance = dmgClass.getMethod("getInstance");
            Object dmg = getInstance.invoke(null);
            Method getDisplayInfo = dmgClass.getMethod("getDisplayInfo", int.class);
            Object displayInfo = getDisplayInfo.invoke(dmg, 0);
            if (displayInfo != null) {
                Field wField = displayInfo.getClass().getField("logicalWidth");
                Field hField = displayInfo.getClass().getField("logicalHeight");
                Field rField = displayInfo.getClass().getField("rotation");
                int w = wField.getInt(displayInfo);
                int h = hField.getInt(displayInfo);
                int rot = rField.getInt(displayInfo);
                if (w > 0 && h > 0) {
                    return new int[]{w, h, rot};
                }
            }
        } catch (Throwable ignored) {
            // Thu fallback ben duoi
        }
        return new int[]{0, 0, 0};
    }

    public static String getBuildInfoSummary() {
        return Build.MODEL + " (SDK " + Build.VERSION.SDK_INT + ")";
    }

    public void shutdown() {
        if (this.uiAutomation != null) {
            try {
                Method disconnect = UiAutomation.class.getMethod("disconnect");
                disconnect.invoke(this.uiAutomation);
            } catch (Throwable ignored) {
            }
            this.uiAutomation = null;
        }
        this.handlerThread.quitSafely();
    }
}
