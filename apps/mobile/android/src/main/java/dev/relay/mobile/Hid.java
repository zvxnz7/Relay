package dev.relay.mobile;

import android.view.KeyEvent;

/** Android key codes to USB HID keyboard usages. */
final class Hid {
    static int usage(int key) {
        if(key>=KeyEvent.KEYCODE_A && key<=KeyEvent.KEYCODE_Z) return 4+key-KeyEvent.KEYCODE_A;
        if(key>=KeyEvent.KEYCODE_1 && key<=KeyEvent.KEYCODE_9) return 0x1e+key-KeyEvent.KEYCODE_1;
        if(key>=KeyEvent.KEYCODE_F1 && key<=KeyEvent.KEYCODE_F12) return 0x3a+key-KeyEvent.KEYCODE_F1;
        switch(key) {
            case KeyEvent.KEYCODE_0:return 0x27; case KeyEvent.KEYCODE_ENTER:return 0x28;
            case KeyEvent.KEYCODE_ESCAPE:return 0x29; case KeyEvent.KEYCODE_DEL:return 0x2a;
            case KeyEvent.KEYCODE_TAB:return 0x2b; case KeyEvent.KEYCODE_SPACE:return 0x2c;
            case KeyEvent.KEYCODE_MINUS:return 0x2d; case KeyEvent.KEYCODE_EQUALS:return 0x2e;
            case KeyEvent.KEYCODE_LEFT_BRACKET:return 0x2f; case KeyEvent.KEYCODE_RIGHT_BRACKET:return 0x30;
            case KeyEvent.KEYCODE_BACKSLASH:return 0x31; case KeyEvent.KEYCODE_SEMICOLON:return 0x33;
            case KeyEvent.KEYCODE_APOSTROPHE:return 0x34; case KeyEvent.KEYCODE_GRAVE:return 0x35;
            case KeyEvent.KEYCODE_COMMA:return 0x36; case KeyEvent.KEYCODE_PERIOD:return 0x37;
            case KeyEvent.KEYCODE_SLASH:return 0x38; case KeyEvent.KEYCODE_CAPS_LOCK:return 0x39;
            case KeyEvent.KEYCODE_INSERT:return 0x49; case KeyEvent.KEYCODE_MOVE_HOME:return 0x4a;
            case KeyEvent.KEYCODE_PAGE_UP:return 0x4b; case KeyEvent.KEYCODE_FORWARD_DEL:return 0x4c;
            case KeyEvent.KEYCODE_MOVE_END:return 0x4d; case KeyEvent.KEYCODE_PAGE_DOWN:return 0x4e;
            case KeyEvent.KEYCODE_DPAD_RIGHT:return 0x4f; case KeyEvent.KEYCODE_DPAD_LEFT:return 0x50;
            case KeyEvent.KEYCODE_DPAD_DOWN:return 0x51; case KeyEvent.KEYCODE_DPAD_UP:return 0x52;
            case KeyEvent.KEYCODE_CTRL_LEFT:return 0xe0; case KeyEvent.KEYCODE_SHIFT_LEFT:return 0xe1;
            case KeyEvent.KEYCODE_ALT_LEFT:return 0xe2; case KeyEvent.KEYCODE_META_LEFT:return 0xe3;
            case KeyEvent.KEYCODE_CTRL_RIGHT:return 0xe4; case KeyEvent.KEYCODE_SHIFT_RIGHT:return 0xe5;
            case KeyEvent.KEYCODE_ALT_RIGHT:return 0xe6; case KeyEvent.KEYCODE_META_RIGHT:return 0xe7;
            default:return 0;
        }
    }
    static int[] ascii(char c) {
        if(c>='a'&&c<='z') return new int[]{4+c-'a',0};
        if(c>='A'&&c<='Z') return new int[]{4+c-'A',1};
        String base="1234567890-=[]\\;'" + (char)96 + ",./";
        String upper="!@#$%^&*()_+{}|:\"~<>?";
        int[] usages={0x1e,0x1f,0x20,0x21,0x22,0x23,0x24,0x25,0x26,0x27,0x2d,0x2e,0x2f,0x30,0x31,0x33,0x34,0x35,0x36,0x37,0x38};
        int i=base.indexOf(c); if(i>=0) return new int[]{usages[i],0};
        i=upper.indexOf(c); if(i>=0) return new int[]{usages[i],1};
        if(c==' ') return new int[]{0x2c,0};
        if(c=='\n'||c=='\r') return new int[]{0x28,0};
        if(c=='\t') return new int[]{0x2b,0};
        return null;
    }
    private Hid() {}
}