package si.winc;

import android.os.Bundle;
import android.view.View;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.google.androidgamesdk.GameActivity;

/**
 * 加载 libwinc.so 的 GameActivity，内容区让开状态栏、导航栏、刘海和软键盘：winc 的绘图表面只
 * 覆盖其间的区域，标签栏和底部状态栏不被遮住。
 *
 * <p>Android 15 起应用一律铺满全屏（edge-to-edge），系统栏下面的区域要应用自己留出，这里统一按
 * insets 给内容区加内边距；留出的部分显示窗口底色（见 themes.xml）。insets 不消耗，GameActivity
 * 仍能收到软键盘的变化。
 */
public class WincActivity extends GameActivity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        View content = findViewById(android.R.id.content);
        ViewCompat.setOnApplyWindowInsetsListener(content, (view, insets) -> {
            Insets bars = insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout());
            Insets ime = insets.getInsets(WindowInsetsCompat.Type.ime());
            view.setPadding(bars.left, bars.top, bars.right, Math.max(bars.bottom, ime.bottom));
            return insets;
        });
    }
}
