/**
 * [INPUT]: depends on UiAutomatorBridge, android.graphics.Bitmap, android.graphics.Rect, java.io.ByteArrayOutputStream, java.nio.ByteBuffer
 * [OUTPUT]: provides ScreenCapture.capture returning CaptureResult (JPEG/WebP/PNG/raw RGBA bytes + timing metadata)
 * [POS]: screen capture subsystem within device-agent; used by Main for screenshot and post-action act captures
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import android.app.UiAutomation;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.os.Build;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.Locale;

public final class ScreenCapture {
    private final UiAutomatorBridge bridge;

    public ScreenCapture(UiAutomatorBridge bridge) {
        this.bridge = bridge;
    }

    public static final class CaptureResult {
        public final JSONObject metadata;
        public final byte[] bytes;

        public CaptureResult(JSONObject metadata, byte[] bytes) {
            this.metadata = metadata;
            this.bytes = bytes;
        }
    }

    public CaptureResult capture(String format, int quality, int maxWidth) throws JSONException {
        String fmt = (format == null || format.isEmpty()) ? "jpeg" : format.trim().toLowerCase(Locale.ROOT);
        int q = quality > 0 && quality <= 100 ? quality : 80;

        long t0 = System.nanoTime();
        Bitmap bitmap = takeBitmap();
        long t1 = System.nanoTime();

        if (bitmap == null) {
            throw new RuntimeException("Failed to capture screenshot via UiAutomation and SurfaceControl");
        }

        int origW = bitmap.getWidth();
        int origH = bitmap.getHeight();
        Bitmap target = bitmap;
        try {
            if (maxWidth > 0 && origW > maxWidth) {
                int targetH = Math.max(1, (int) Math.round((double) origH * maxWidth / origW));
                target = Bitmap.createScaledBitmap(bitmap, maxWidth, targetH, true);
                if (target != bitmap) {
                    bitmap.recycle();
                }
            }

            int outW = target.getWidth();
            int outH = target.getHeight();
            long t2 = System.nanoTime();
            byte[] encoded = encodeBitmap(target, fmt, q);
            long t3 = System.nanoTime();

            JSONObject meta = new JSONObject();
            meta.put("width", outW);
            meta.put("height", outH);
            meta.put("orig_width", origW);
            meta.put("orig_height", origH);
            meta.put("format", fmt);
            meta.put("bytes", encoded.length);
            meta.put("capture_ms", roundMs(t1 - t0));
            meta.put("encode_ms", roundMs(t3 - t2));
            return new CaptureResult(meta, encoded);
        } finally {
            if (target != null && !target.isRecycled()) {
                target.recycle();
            }
        }
    }

    private Bitmap takeBitmap() {
        UiAutomation uia = this.bridge.getUiAutomation();
        if (uia != null) {
            try {
                Bitmap bmp = uia.takeScreenshot();
                if (bmp != null) {
                    return bmp;
                }
            } catch (Throwable ignored) {
                // Fallback sang SurfaceControl
            }
        }
        return captureViaSurfaceControl();
    }

    private Bitmap captureViaSurfaceControl() {
        int[] dims = this.bridge.getDisplayDimensions();
        int w = dims[0];
        int h = dims[1];
        int rot = dims[2];
        if (w <= 0 || h <= 0) {
            return null;
        }
        try {
            Class<?> sc = Class.forName("android.view.SurfaceControl");
            try {
                Method m = sc.getMethod("screenshot", Rect.class, int.class, int.class, int.class);
                Object res = m.invoke(null, new Rect(), w, h, rot);
                if (res instanceof Bitmap) {
                    return (Bitmap) res;
                }
            } catch (NoSuchMethodException ignored) {
            }
            Method legacy = sc.getMethod("screenshot", int.class, int.class);
            Object res = legacy.invoke(null, w, h);
            if (res instanceof Bitmap) {
                return (Bitmap) res;
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private static byte[] encodeBitmap(Bitmap bmp, String fmt, int quality) {
        if ("raw".equals(fmt)) {
            int size = bmp.getByteCount();
            ByteBuffer buf = ByteBuffer.allocate(size);
            bmp.copyPixelsToBuffer(buf);
            return buf.array();
        }
        Bitmap.CompressFormat compressFormat;
        int q = quality;
        if ("png".equals(fmt)) {
            compressFormat = Bitmap.CompressFormat.PNG;
            q = 100;
        } else if ("webp".equals(fmt)) {
            if (Build.VERSION.SDK_INT >= 30) {
                compressFormat = Bitmap.CompressFormat.WEBP_LOSSY;
            } else {
                compressFormat = getLegacyWebpFormat();
            }
        } else {
            compressFormat = Bitmap.CompressFormat.JPEG;
        }
        ByteArrayOutputStream baos = new ByteArrayOutputStream(64 * 1024);
        bmp.compress(compressFormat, q, baos);
        return baos.toByteArray();
    }

    @SuppressWarnings("deprecation")
    private static Bitmap.CompressFormat getLegacyWebpFormat() {
        return Bitmap.CompressFormat.WEBP;
    }

    private static double roundMs(long nanos) {
        return Math.round(nanos / 10_000.0) / 100.0;
    }
}
