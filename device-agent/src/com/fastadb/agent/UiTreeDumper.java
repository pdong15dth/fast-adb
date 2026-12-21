/**
 * [INPUT]: depends on UiAutomatorBridge, android.view.accessibility.AccessibilityNodeInfo, android.view.accessibility.AccessibilityWindowInfo, android.graphics.Rect, org.json.*
 * [OUTPUT]: provides UiTreeDumper supporting dump (compact/json/xml), find, and cached ref coordinate lookup
 * [POS]: UI perception subsystem within device-agent; supplies low-token accessibility trees and semantic element targeting
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

public final class UiTreeDumper {
    private static final int MAX_DEPTH = 64;

    private final UiAutomatorBridge bridge;
    private final Map<Integer, int[]> refCenters = new HashMap<>();
    private final Map<Integer, JSONObject> refNodes = new HashMap<>();

    public UiTreeDumper(UiAutomatorBridge bridge) {
        this.bridge = bridge;
    }

    public synchronized JSONObject dump(String format, boolean compact, boolean interactiveOnly) throws JSONException {
        UiAutomation uia = this.bridge.getUiAutomation();
        if (uia == null) {
            throw new IllegalStateException("UiAutomation unavailable: " + this.bridge.getLastError());
        }
        String fmt = (format == null || format.isEmpty()) ? "compact" : format.trim().toLowerCase(Locale.ROOT);
        long t0 = System.nanoTime();

        this.refCenters.clear();
        this.refNodes.clear();
        int[] refCounter = new int[]{0};
        JSONArray flatNodes = new JSONArray();
        StringBuilder compactText = new StringBuilder(2048);
        StringBuilder xmlText = "xml".equals(fmt) ? new StringBuilder(4096) : null;
        if (xmlText != null) {
            xmlText.append("<?xml version=\"1.0\" encoding=\"UTF-8\"?><hierarchy rotation=\"")
                    .append(this.bridge.getDisplayDimensions()[2])
                    .append("\">");
        }

        List<AccessibilityNodeInfo> roots = collectRoots(uia);
        for (AccessibilityNodeInfo root : roots) {
            try {
                traverse(root, 0, compact, interactiveOnly, refCounter, flatNodes, compactText, xmlText);
            } finally {
                root.recycle();
            }
        }
        if (xmlText != null) {
            xmlText.append("</hierarchy>");
        }

        long t1 = System.nanoTime();
        JSONObject result = new JSONObject();
        result.put("format", fmt);
        result.put("node_count", flatNodes.length());
        result.put("dump_ms", Math.round((t1 - t0) / 10_000.0) / 100.0);

        if ("json".equals(fmt)) {
            result.put("nodes", flatNodes);
        } else if ("xml".equals(fmt)) {
            result.put("xml", xmlText.toString());
        } else {
            result.put("text", compactText.toString().trim());
            result.put("nodes", flatNodes);
        }
        return result;
    }

    public synchronized JSONArray find(JSONObject query) throws JSONException {
        // Neu truy van theo ref thi kiem tra cache truoc
        if (query.has("ref") && !query.isNull("ref")) {
            int ref = query.getInt("ref");
            JSONObject cached = this.refNodes.get(ref);
            JSONArray out = new JSONArray();
            if (cached != null) {
                out.put(cached);
                return out;
            }
        }
        // Quet lai cay UI de lay toa do moi nhat
        JSONObject dumped = dump("json", true, false);
        JSONArray nodes = dumped.getJSONArray("nodes");
        JSONArray matches = new JSONArray();
        for (int i = 0; i < nodes.length(); i++) {
            JSONObject node = nodes.getJSONObject(i);
            if (matchesQuery(node, query)) {
                matches.put(node);
            }
        }
        return matches;
    }

    public synchronized int[] resolveRefCenter(int ref) {
        return this.refCenters.get(ref);
    }

    private static List<AccessibilityNodeInfo> collectRoots(UiAutomation uia) {
        List<AccessibilityNodeInfo> roots = new ArrayList<>();
        try {
            List<AccessibilityWindowInfo> windows = uia.getWindows();
            if (windows != null && !windows.isEmpty()) {
                for (AccessibilityWindowInfo win : windows) {
                    try {
                        AccessibilityNodeInfo root = win.getRoot();
                        if (root != null) {
                            roots.add(root);
                        }
                    } finally {
                        win.recycle();
                    }
                }
            }
        } catch (Throwable ignored) {
            // Fallback sang getRootInActiveWindow
        }
        if (roots.isEmpty()) {
            AccessibilityNodeInfo active = uia.getRootInActiveWindow();
            if (active != null) {
                roots.add(active);
            }
        }
        return roots;
    }

    private void traverse(
            AccessibilityNodeInfo node,
            int depth,
            boolean compact,
            boolean interactiveOnly,
            int[] refCounter,
            JSONArray flatNodes,
            StringBuilder compactText,
            StringBuilder xmlText
    ) throws JSONException {
        if (node == null || depth > MAX_DEPTH) {
            return;
        }
        if (!node.isVisibleToUser() && compact && xmlText == null) {
            return;
        }

        Rect rect = new Rect();
        node.getBoundsInScreen(rect);
        boolean nonEmpty = rect.width() > 0 && rect.height() > 0;
        String text = safeString(node.getText());
        String desc = safeString(node.getContentDescription());
        String viewId = safeString(node.getViewIdResourceName());
        String cls = safeString(node.getClassName());
        String pkg = safeString(node.getPackageName());

        boolean clickable = node.isClickable();
        boolean editable = node.isEditable();
        boolean scrollable = node.isScrollable();
        boolean checkable = node.isCheckable();
        boolean checked = node.isChecked();
        boolean focused = node.isFocused();
        boolean selected = node.isSelected();
        boolean enabled = node.isEnabled();
        boolean interactive = clickable || editable || scrollable || checkable;
        boolean hasLabel = !text.isEmpty() || !desc.isEmpty();

        if (xmlText != null) {
            appendXmlOpen(xmlText, node, text, desc, viewId, cls, pkg, rect);
        }

        boolean keep = nonEmpty && (interactiveOnly ? interactive : (!compact || interactive || hasLabel));
        if (keep) {
            refCounter[0]++;
            int ref = refCounter[0];
            int cx = rect.centerX();
            int cy = rect.centerY();

            JSONObject obj = new JSONObject();
            obj.put("ref", ref);
            if (!text.isEmpty()) obj.put("text", text);
            if (!desc.isEmpty()) obj.put("desc", desc);
            if (!viewId.isEmpty()) obj.put("id", viewId);
            obj.put("class", shortClass(cls));
            if (!pkg.isEmpty()) obj.put("pkg", pkg);
            obj.put("bounds", new JSONArray(new int[]{rect.left, rect.top, rect.right, rect.bottom}));
            obj.put("center", new JSONArray(new int[]{cx, cy}));
            if (clickable) obj.put("clickable", true);
            if (editable) obj.put("editable", true);
            if (scrollable) obj.put("scrollable", true);
            if (checked) obj.put("checked", true);
            if (focused) obj.put("focused", true);
            if (selected) obj.put("selected", true);
            if (!enabled) obj.put("enabled", false);

            this.refCenters.put(ref, new int[]{cx, cy});
            this.refNodes.put(ref, obj);
            flatNodes.put(obj);

            if (compactText != null) {
                compactText.append('[').append(ref).append("] ").append(shortClass(cls));
                if (!text.isEmpty()) compactText.append(" \"").append(escapeCompact(text)).append('"');
                if (!desc.isEmpty() && !desc.equals(text)) compactText.append(" desc=\"").append(escapeCompact(desc)).append('"');
                compactText.append(" @(").append(cx).append(',').append(cy).append(')');
                compactText.append(" [").append(rect.left).append(',').append(rect.top).append(',')
                        .append(rect.right).append(',').append(rect.bottom).append(']');
                if (!viewId.isEmpty()) compactText.append(" id=").append(shortId(viewId));
                List<String> flags = collectFlags(clickable, editable, scrollable, checked, focused, selected, enabled);
                if (!flags.isEmpty()) {
                    compactText.append(" [").append(joinStrings(flags, ",")).append(']');
                }
                compactText.append('\n');
            }
        }

        int childCount = node.getChildCount();
        for (int i = 0; i < childCount; i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null) {
                try {
                    traverse(child, depth + 1, compact, interactiveOnly, refCounter, flatNodes, compactText, xmlText);
                } finally {
                    child.recycle();
                }
            }
        }

        if (xmlText != null) {
            xmlText.append("</node>");
        }
    }

    private static boolean matchesQuery(JSONObject node, JSONObject query) {
        String text = node.optString("text", "");
        String desc = node.optString("desc", "");
        String id = node.optString("id", "");
        String cls = node.optString("class", "");

        if (query.has("ref") && !query.isNull("ref") && node.optInt("ref", -1) != query.optInt("ref", -2)) {
            return false;
        }
        String eqText = query.optString("text", "");
        if (!eqText.isEmpty() && !text.equalsIgnoreCase(eqText)) return false;

        String hasText = query.optString("text_contains", "");
        if (!hasText.isEmpty() && !text.toLowerCase(Locale.ROOT).contains(hasText.toLowerCase(Locale.ROOT))) return false;

        String eqDesc = query.optString("desc", "");
        if (!eqDesc.isEmpty() && !desc.equalsIgnoreCase(eqDesc)) return false;

        String hasDesc = query.optString("desc_contains", "");
        if (!hasDesc.isEmpty() && !desc.toLowerCase(Locale.ROOT).contains(hasDesc.toLowerCase(Locale.ROOT))) return false;

        String resId = query.optString("resource_id", "");
        if (!resId.isEmpty() && !id.toLowerCase(Locale.ROOT).contains(resId.toLowerCase(Locale.ROOT))) return false;

        String clsFilter = query.optString("class_name", "");
        if (!clsFilter.isEmpty() && !cls.toLowerCase(Locale.ROOT).contains(clsFilter.toLowerCase(Locale.ROOT))) return false;

        return true;
    }

    private static void appendXmlOpen(
            StringBuilder sb,
            AccessibilityNodeInfo node,
            String text,
            String desc,
            String id,
            String cls,
            String pkg,
            Rect rect
    ) {
        sb.append("<node text=\"").append(escapeXml(text))
                .append("\" resource-id=\"").append(escapeXml(id))
                .append("\" class=\"").append(escapeXml(cls))
                .append("\" package=\"").append(escapeXml(pkg))
                .append("\" content-desc=\"").append(escapeXml(desc))
                .append("\" checkable=\"").append(node.isCheckable())
                .append("\" checked=\"").append(node.isChecked())
                .append("\" clickable=\"").append(node.isClickable())
                .append("\" enabled=\"").append(node.isEnabled())
                .append("\" focusable=\"").append(node.isFocusable())
                .append("\" focused=\"").append(node.isFocused())
                .append("\" scrollable=\"").append(node.isScrollable())
                .append("\" selected=\"").append(node.isSelected())
                .append("\" bounds=\"[").append(rect.left).append(',').append(rect.top)
                .append("][").append(rect.right).append(',').append(rect.bottom).append("]\">");
    }

    private static String safeString(CharSequence cs) {
        return cs == null ? "" : cs.toString();
    }

    private static String shortClass(String cls) {
        int idx = cls.lastIndexOf('.');
        return idx >= 0 && idx + 1 < cls.length() ? cls.substring(idx + 1) : cls;
    }

    private static String shortId(String viewId) {
        int idx = viewId.indexOf(":id/");
        return idx >= 0 && idx + 4 < viewId.length() ? viewId.substring(idx + 4) : viewId;
    }

    private static String escapeCompact(String s) {
        return s.replace("\n", "\\n").replace("\r", "").replace("\"", "'");
    }

    private static String escapeXml(String s) {
        return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
                .replace("\"", "&quot;").replace("'", "&apos;");
    }

    private static List<String> collectFlags(
            boolean clickable, boolean editable, boolean scrollable,
            boolean checked, boolean focused, boolean selected, boolean enabled
    ) {
        if (!clickable && !editable && !scrollable && !checked && !focused && !selected && enabled) {
            return Collections.emptyList();
        }
        List<String> flags = new ArrayList<>(4);
        if (clickable) flags.add("clickable");
        if (editable) flags.add("editable");
        if (scrollable) flags.add("scrollable");
        if (checked) flags.add("checked");
        if (focused) flags.add("focused");
        if (selected) flags.add("selected");
        if (!enabled) flags.add("disabled");
        return flags;
    }

    private static String joinStrings(List<String> items, String sep) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < items.size(); i++) {
            if (i > 0) sb.append(sep);
            sb.append(items.get(i));
        }
        return sb.toString();
    }
}
