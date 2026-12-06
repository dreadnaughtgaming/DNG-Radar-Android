package com.jeffrey.dng;

import android.app.NativeActivity;
import android.net.wifi.WifiManager;
import android.os.Bundle;
import android.util.Log;

/**
 * The app itself is native Rust. This thin activity only holds the Wi-Fi multicast lock:
 * without it Android drops the multicast packets that radars use to announce themselves.
 */
public class MainActivity extends NativeActivity {
    private WifiManager.MulticastLock multicastLock;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        try {
            WifiManager wifi = (WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE);
            if (wifi != null) {
                multicastLock = wifi.createMulticastLock("dng-radar");
                multicastLock.setReferenceCounted(false);
                multicastLock.acquire();
            }
        } catch (Exception e) {
            Log.w("DNG", "Could not acquire the multicast lock", e);
        }
    }

    @Override
    protected void onDestroy() {
        if (multicastLock != null && multicastLock.isHeld()) {
            multicastLock.release();
        }
        super.onDestroy();
    }
}
