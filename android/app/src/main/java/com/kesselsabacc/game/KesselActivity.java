package com.kesselsabacc.game;

import android.app.NativeActivity;
import android.os.Process;

public final class KesselActivity extends NativeActivity {
	@Override
	protected void onDestroy() {
		if (isFinishing()) {
			Process.killProcess(Process.myPid());
			return;
		}
		super.onDestroy();
	}
}
