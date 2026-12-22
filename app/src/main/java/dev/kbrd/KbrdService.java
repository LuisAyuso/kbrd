package dev.kbrd;

import android.graphics.PixelFormat;
import android.inputmethodservice.InputMethodService;
import android.view.Choreographer;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** The keyboard: a SurfaceView that the Rust side draws into with dfui. */
public final class KbrdService extends InputMethodService
        implements SurfaceHolder.Callback, Choreographer.FrameCallback {
    static {
        System.loadLibrary("kbrd");
        nativeInit();
    }

    private static final int HEIGHT_DP = 250;
    /** Transparent strip above the keys for popups; keep in step with OVERHANG in keyboard.rs. */
    private static final int OVERHANG_DP = 64;

    private static native void nativeInit();
    private native void nativeSurface(Object surface, int w, int h, float density);
    private native void nativeSurfaceGone();
    private native void nativeTouch(int action, float x, float y, float density);
    /** Ms until the next frame is due, 0 for the next vsync, -1 for none. */
    private native long nativeFrame();

    /** The pointer the keyboard follows; a new finger takes over from it. */
    private int active = -1;

    private float density() {
        return getResources().getDisplayMetrics().density;
    }

    private void touch(int action, MotionEvent e, int index) {
        nativeTouch(action, e.getX(index), e.getY(index), density());
    }

    private boolean onTouch(MotionEvent e) {
        int i = e.getActionIndex();
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN: {
                // Rolling to the next key types the one held so far.
                int held = active < 0 ? -1 : e.findPointerIndex(active);
                if (held >= 0) touch(2, e, held);
                active = e.getPointerId(i);
                touch(0, e, i);
                break;
            }
            case MotionEvent.ACTION_MOVE: {
                int a = active < 0 ? -1 : e.findPointerIndex(active);
                if (a >= 0) touch(1, e, a);
                break;
            }
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                if (e.getPointerId(i) == active) {
                    touch(2, e, i);
                    active = -1;
                }
                break;
            case MotionEvent.ACTION_CANCEL:
                nativeTouch(3, 0, 0, density());
                active = -1;
                break;
            default:
                return true;
        }
        requestFrame();
        return true;
    }

    @Override
    public View onCreateInputView() {
        SurfaceView v = new SurfaceView(this);
        v.setZOrderOnTop(true);
        v.getHolder().setFormat(PixelFormat.TRANSLUCENT);
        v.getHolder().addCallback(this);
        v.setOnTouchListener((view, e) -> onTouch(e));
        View navBar = new View(this);
        navBar.setBackgroundColor(0xff1b1d22);
        // A bare SurfaceView would take the whole screen under the IME's wrap_content.
        LinearLayout frame = new LinearLayout(this);
        frame.setOrientation(LinearLayout.VERTICAL);
        frame.addView(v, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Math.round((HEIGHT_DP + OVERHANG_DP) * density())));
        frame.addView(navBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0));
        frame.setOnApplyWindowInsetsListener((view, insets) -> {
            navBar.getLayoutParams().height = insets.getSystemWindowInsetBottom();
            navBar.requestLayout();
            return insets;
        });
        return frame;
    }

    /** The app keeps the strip above the keys, and touches there reach it. */
    @Override
    public void onComputeInsets(Insets out) {
        super.onComputeInsets(out);
        int overhang = Math.round(OVERHANG_DP * density());
        out.contentTopInsets += overhang;
        out.visibleTopInsets += overhang;
        out.touchableInsets = Insets.TOUCHABLE_INSETS_CONTENT;
    }

    @Override
    public boolean onEvaluateFullscreenMode() {
        return false;
    }

    /** Replaces any frame already scheduled, which may be a later timer's. */
    private void requestFrame(long delayMs) {
        Choreographer c = Choreographer.getInstance();
        c.removeFrameCallback(this);
        c.postFrameCallbackDelayed(this, delayMs);
    }

    private void requestFrame() {
        requestFrame(0);
    }

    @Override
    public void doFrame(long frameTimeNanos) {
        long next = nativeFrame();
        if (next >= 0) {
            requestFrame(next);
        }
    }

    @Override
    public void surfaceCreated(SurfaceHolder h) {}

    @Override
    public void surfaceChanged(SurfaceHolder h, int format, int w, int height) {
        nativeSurface(h.getSurface(), w, height, density());
        requestFrame();
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder h) {
        nativeSurfaceGone();
    }

    // Called from Rust.

    void commit(String text) {
        InputConnection ic = getCurrentInputConnection();
        if (ic != null) ic.commitText(text, 1);
    }

    void backspace() {
        InputConnection ic = getCurrentInputConnection();
        if (ic == null) return;
        ic.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL));
        ic.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DEL));
    }

    void enter() {
        InputConnection ic = getCurrentInputConnection();
        EditorInfo ei = getCurrentInputEditorInfo();
        if (ic == null) return;
        int action = ei == null ? EditorInfo.IME_ACTION_NONE : ei.imeOptions & EditorInfo.IME_MASK_ACTION;
        boolean noEnterAction = ei != null && (ei.imeOptions & EditorInfo.IME_FLAG_NO_ENTER_ACTION) != 0;
        if (action > EditorInfo.IME_ACTION_NONE && !noEnterAction) {
            ic.performEditorAction(action);
        } else {
            ic.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER));
            ic.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER));
        }
    }
}
