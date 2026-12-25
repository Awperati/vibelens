package io.github.awperati.vibelens;

import android.content.Context;

/** The part written in Rust. See phone/src/android.rs. */
final class Link {
    static {
        System.loadLibrary("vibelens_phone");
    }

    static native void start(Context app, String folder);

    /** Waits for the answer, so never call this on the main thread. */
    static native String ask(String question);

    static native String page();
}
