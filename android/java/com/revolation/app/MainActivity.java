package com.revolation.app;

import android.app.AlertDialog;
import android.app.NativeActivity;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.hardware.input.InputManager;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.widget.EditText;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/** Relie Android à l'application Rust : entrées, fichiers, saisie de texte et cycle de vie. */
public final class MainActivity extends NativeActivity {
    private static final String TAG = "REVOLATION";
    private static final int PICK = 7;

    private final StringBuilder events = new StringBuilder();
    private final Map<String, Boolean> axes = new HashMap<>();
    private volatile String[] picked;
    private volatile String typed;
    private volatile boolean background;
    private WifiManager.MulticastLock multicast;

    @Override
    protected void onCreate(Bundle state) {
        unpack();
        super.onCreate(state);
        // Sans cela, NativeActivity garderait les entrées pour elle.
        getWindow().takeInputQueue(null);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        if (Build.VERSION.SDK_INT >= 28) {
            getWindow().getAttributes().layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        immersive();
        InputManager im = (InputManager) getSystemService(Context.INPUT_SERVICE);
        im.registerInputDeviceListener(new InputManager.InputDeviceListener() {
            @Override public void onInputDeviceAdded(int id) { pads(); }
            @Override public void onInputDeviceRemoved(int id) { pads(); }
            @Override public void onInputDeviceChanged(int id) { pads(); }
        }, null);
        pads();
    }

    @Override
    protected void onResume() {
        super.onResume();
        background = false;
        immersive();
        // Nécessaire pour trouver l'autre joueur sur le réseau local (câble link).
        WifiManager wifi = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
        if (wifi != null) {
            multicast = wifi.createMulticastLock(TAG);
            multicast.acquire();
        }
    }

    @Override
    protected void onPause() {
        background = true;
        if (multicast != null && multicast.isHeld()) multicast.release();
        super.onPause();
    }

    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (focus) immersive();
    }

    @SuppressWarnings("deprecation")
    private void immersive() {
        getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    // ---------------------------------------------------------------- Fichiers

    private File root() {
        File ext = getExternalFilesDir(null);
        return ext != null ? ext : getFilesDir();
    }

    /** Déballe les fichiers fournis (jeux, thèmes, musique...) sans jamais écraser ceux du joueur. */
    private void unpack() {
        File root = root();
        try {
            String version = String.valueOf(getPackageManager().getPackageInfo(getPackageName(), 0).lastUpdateTime);
            File mark = new File(root, ".installe");
            if (mark.exists() && new String(Files.readAllBytes(mark.toPath())).equals(version)) return;
            String base = root.getCanonicalPath() + File.separator;
            try (ZipInputStream zip = new ZipInputStream(getAssets().open("data.zip"))) {
                for (ZipEntry e; (e = zip.getNextEntry()) != null; ) {
                    File out = new File(root, e.getName());
                    if (e.isDirectory() || out.exists() || !out.getCanonicalPath().startsWith(base)) continue;
                    out.getParentFile().mkdirs();
                    File tmp = new File(out.getPath() + ".part");
                    copy(zip, tmp);
                    if (!tmp.renameTo(out)) tmp.delete();
                }
            }
            Files.write(mark.toPath(), version.getBytes());
        } catch (Exception e) {
            Log.e(TAG, "installation des fichiers", e);
        }
    }

    private static void copy(InputStream in, File dest) throws IOException {
        try (OutputStream out = new FileOutputStream(dest)) {
            byte[] buf = new byte[1 << 16];
            for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
        }
    }

    public String dataDir() { return root().getAbsolutePath(); }

    public String libDir() { return getApplicationInfo().nativeLibraryDir; }

    public void pickFiles(final String title, final boolean many) {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, many);
            try {
                startActivityForResult(i, PICK);
            } catch (Exception e) {
                Log.e(TAG, "aucun gestionnaire de fichiers", e);
                picked = new String[0];
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK) return;
        final ArrayList<Uri> uris = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            if (data.getClipData() != null) {
                for (int i = 0; i < data.getClipData().getItemCount(); i++) uris.add(data.getClipData().getItemAt(i).getUri());
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        new Thread(() -> {
            ArrayList<String> out = new ArrayList<>();
            File dir = new File(root(), "Import");
            dir.mkdirs();
            for (Uri u : uris) {
                File dest = new File(dir, nameOf(u));
                try (InputStream in = getContentResolver().openInputStream(u)) {
                    copy(in, dest);
                    out.add(dest.getAbsolutePath());
                } catch (Exception e) {
                    Log.e(TAG, "copie impossible", e);
                    dest.delete();
                }
            }
            picked = out.toArray(new String[0]);
        }).start();
    }

    private String nameOf(Uri u) {
        String name = null;
        try (Cursor c = getContentResolver().query(u, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) name = c.getString(0);
        } catch (Exception ignored) {
            // nom par défaut ci-dessous
        }
        // Le nom vient d'une autre application : on n'en garde que le nom de fichier.
        name = name == null ? "fichier" : name.replaceAll("[/\\\\:*?\"<>|\\x00-\\x1f]", "_");
        return name.startsWith(".") ? "_" + name : name;
    }

    public String[] takePicked() {
        String[] p = picked;
        if (p != null) picked = null;
        return p;
    }

    // ------------------------------------------------------------------- Texte

    public void askText(final String title, final String current, final boolean secret) {
        runOnUiThread(() -> {
            Context dark = new android.view.ContextThemeWrapper(this, android.R.style.Theme_Material_Dialog_Alert);
            EditText edit = new EditText(dark);
            edit.setInputType(InputType.TYPE_CLASS_TEXT | (secret ? InputType.TYPE_TEXT_VARIATION_PASSWORD
                    : InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS));
            edit.setSingleLine(true);
            edit.setText(current);
            edit.setSelection(current.length());
            AlertDialog d = new AlertDialog.Builder(this, android.R.style.Theme_Material_Dialog_Alert)
                    .setTitle(title).setView(edit)
                    .setPositiveButton("OK", (x, w) -> typed = edit.getText().toString())
                    .setNegativeButton("Annuler", null).create();
            d.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            d.show();
            edit.requestFocus();
        });
    }

    public String takeText() {
        String t = typed;
        if (t != null) typed = null;
        return t;
    }

    // ----------------------------------------------------------------- Entrées

    private void add(String line) {
        synchronized (events) {
            if (events.length() < 65536) events.append(line).append('\n');
        }
    }

    public String pollEvents() {
        synchronized (events) {
            String s = events.toString();
            events.setLength(0);
            return s;
        }
    }

    public boolean inBackground() { return background; }

    public void quit() { runOnUiThread(this::finishAndRemoveTask); }

    private void pads() {
        boolean found = false;
        for (int id : InputDevice.getDeviceIds()) {
            InputDevice d = InputDevice.getDevice(id);
            found |= d != null && !d.isVirtual() && d.supportsSource(InputDevice.SOURCE_GAMEPAD)
                    && d.hasKeys(KeyEvent.KEYCODE_BUTTON_A)[0];
        }
        add("C " + (found ? 1 : 0));
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        int i = e.getActionIndex();
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                touch("d", e, i);
                break;
            case MotionEvent.ACTION_MOVE:
                for (int k = 0; k < e.getPointerCount(); k++) touch("m", e, k);
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                touch("u", e, i);
                break;
            case MotionEvent.ACTION_CANCEL:
                for (int k = 0; k < e.getPointerCount(); k++) touch("u", e, k);
                break;
            default:
                break;
        }
        return true;
    }

    private void touch(String phase, MotionEvent e, int i) {
        add("T " + phase + " " + e.getPointerId(i) + " " + e.getX(i) + " " + e.getY(i));
    }

    private void axis(String name, boolean down) {
        Boolean old = axes.put(name, down);
        if (old == null ? down : old != down) add("P " + name + (down ? " 1" : " 0"));
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        if (!e.isFromSource(InputDevice.SOURCE_JOYSTICK) || e.getAction() != MotionEvent.ACTION_MOVE) {
            return super.dispatchGenericMotionEvent(e);
        }
        String[] names = {"LeftStickX", "LeftStickY", "RightStickX", "RightStickY"};
        int[] codes = {MotionEvent.AXIS_X, MotionEvent.AXIS_Y, MotionEvent.AXIS_Z, MotionEvent.AXIS_RZ};
        StringBuilder sticks = new StringBuilder("S");
        for (int k = 0; k < 4; k++) {
            sticks.append(' ').append(e.getAxisValue(codes[k]));
            float v = e.getAxisValue(codes[k]) * (k % 2 == 1 ? -1 : 1);
            axis(names[k] + "+", v > 0.55f);
            axis(names[k] + "-", v < -0.55f);
        }
        add(sticks.toString());
        float hx = e.getAxisValue(MotionEvent.AXIS_HAT_X);
        float hy = e.getAxisValue(MotionEvent.AXIS_HAT_Y);
        axis("DPadLeft", hx < -0.5f);
        axis("DPadRight", hx > 0.5f);
        axis("DPadUp", hy < -0.5f);
        axis("DPadDown", hy > 0.5f);
        axis("LeftTrigger2", Math.max(e.getAxisValue(MotionEvent.AXIS_LTRIGGER), e.getAxisValue(MotionEvent.AXIS_BRAKE)) > 0.5f);
        axis("RightTrigger2", Math.max(e.getAxisValue(MotionEvent.AXIS_RTRIGGER), e.getAxisValue(MotionEvent.AXIS_GAS)) > 0.5f);
        return true;
    }

    private static String padName(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_BUTTON_A: return "South";
            case KeyEvent.KEYCODE_BUTTON_B: return "East";
            case KeyEvent.KEYCODE_BUTTON_X: return "West";
            case KeyEvent.KEYCODE_BUTTON_Y: return "North";
            case KeyEvent.KEYCODE_BUTTON_L1: return "LeftTrigger";
            case KeyEvent.KEYCODE_BUTTON_R1: return "RightTrigger";
            case KeyEvent.KEYCODE_BUTTON_L2: return "LeftTrigger2";
            case KeyEvent.KEYCODE_BUTTON_R2: return "RightTrigger2";
            case KeyEvent.KEYCODE_BUTTON_THUMBL: return "LeftThumb";
            case KeyEvent.KEYCODE_BUTTON_THUMBR: return "RightThumb";
            case KeyEvent.KEYCODE_BUTTON_START: return "Start";
            case KeyEvent.KEYCODE_BUTTON_SELECT: return "Select";
            case KeyEvent.KEYCODE_BUTTON_MODE: return "Mode";
            case KeyEvent.KEYCODE_DPAD_UP: return "DPadUp";
            case KeyEvent.KEYCODE_DPAD_DOWN: return "DPadDown";
            case KeyEvent.KEYCODE_DPAD_LEFT: return "DPadLeft";
            case KeyEvent.KEYCODE_DPAD_RIGHT: return "DPadRight";
            case KeyEvent.KEYCODE_DPAD_CENTER: return "South";
            default: return null;
        }
    }

    private static String keyName(int code) {
        if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) return String.valueOf((char) ('A' + code - KeyEvent.KEYCODE_A));
        if (code >= KeyEvent.KEYCODE_0 && code <= KeyEvent.KEYCODE_9) return String.valueOf(code - KeyEvent.KEYCODE_0);
        if (code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12) return "F" + (code - KeyEvent.KEYCODE_F1 + 1);
        switch (code) {
            case KeyEvent.KEYCODE_BACK:
            case KeyEvent.KEYCODE_ESCAPE: return "Escape";
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER: return "Enter";
            case KeyEvent.KEYCODE_SPACE: return "Space";
            case KeyEvent.KEYCODE_TAB: return "Tab";
            case KeyEvent.KEYCODE_DEL: return "Backspace";
            case KeyEvent.KEYCODE_DPAD_UP: return "Up";
            case KeyEvent.KEYCODE_DPAD_DOWN: return "Down";
            case KeyEvent.KEYCODE_DPAD_LEFT: return "Left";
            case KeyEvent.KEYCODE_DPAD_RIGHT: return "Right";
            default: return null;
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        boolean pad = e.isFromSource(InputDevice.SOURCE_GAMEPAD) || e.isFromSource(InputDevice.SOURCE_JOYSTICK);
        boolean arrow = code >= KeyEvent.KEYCODE_DPAD_UP && code <= KeyEvent.KEYCODE_DPAD_CENTER;
        String name = pad || KeyEvent.isGamepadButton(code) || (arrow && !physicalKeyboard(e)) ? padName(code) : null;
        String line = name != null ? "P " + name : keyName(code) != null ? "K " + keyName(code) : null;
        if (line == null) return super.dispatchKeyEvent(e);
        if (e.getRepeatCount() == 0) add(line + (e.getAction() == KeyEvent.ACTION_DOWN ? " 1" : " 0"));
        return true;
    }

    /** La télécommande d'une TV envoie des flèches sans être un clavier : on la traite comme une manette. */
    private static boolean physicalKeyboard(KeyEvent e) {
        InputDevice d = e.getDevice();
        return d != null && d.getKeyboardType() == InputDevice.KEYBOARD_TYPE_ALPHABETIC;
    }
}
