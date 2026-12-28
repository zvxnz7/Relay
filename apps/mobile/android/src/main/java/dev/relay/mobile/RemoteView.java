package dev.relay.mobile;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;
import java.util.function.Consumer;
import org.json.JSONObject;

final class RemoteView extends FrameLayout implements SurfaceHolder.Callback {
    interface Input { void send(JSONObject event); }
    private final SurfaceView surface;
    private final long handle;
    private final String sessionId;
    private final int width, height;
    private final boolean audio;
    private final Input input;
    private final Consumer<String> failure;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private VideoPlayer player;
    private boolean trackpad, down, held, longPressed, multi;
    private float lastX, lastY, startX, startY, scrollY;
    private final Runnable hold = () -> {
        if (!down || multi) return;
        longPressed = true;
        if (held) { button("left",false); held = false; }
        if (trackpad) { button("left",true); held = true; }
        else { button("right",true); button("right",false); }
    };

    RemoteView(Context context,long handle,String sessionId,int width,int height,boolean audio,Input input,Consumer<String> failure) {
        super(context);
        this.handle=handle; this.sessionId=sessionId; this.width=width; this.height=height; this.audio=audio; this.input=input; this.failure=failure;
        setBackgroundColor(0xff080c13);
        setFocusable(true);
        surface=new SurfaceView(context);
        surface.getHolder().addCallback(this);
        addView(surface);
    }
    void setTrackpad(boolean value) { trackpad=value; }
    void releaseInput() {
        handler.removeCallbacks(hold);
        if (held) { button("left",false); held=false; }
        for(int i=0;i<BUTTON_BITS.length;i++) if((buttons&BUTTON_BITS[i])!=0) button(BUTTON_NAMES[i],false);
        buttons=0; down=false; multi=false; longPressed=false;
    }
    void close() {
        releaseInput();
        if (player!=null) { player.stop(); player=null; }
    }
    @Override public void surfaceCreated(SurfaceHolder holder) {
        if (width <= 0 || height <= 0) { failure.accept("Invalid remote display size"); return; }
        player=new VideoPlayer(handle,sessionId,holder.getSurface(),width,height,audio,failure);
        player.start();
    }
    @Override public void surfaceChanged(SurfaceHolder h,int format,int w,int hgt) {}
    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        releaseInput();
        if (player!=null) { player.stop(); player=null; }
    }
    private int fittedWidth, fittedHeight;
    @Override protected void onMeasure(int ws,int hs) {
        int w=MeasureSpec.getSize(ws), h=MeasureSpec.getSize(hs);
        setMeasuredDimension(w,h);
        float scale=Math.min((float)w/Math.max(1,width),(float)h/Math.max(1,height));
        fittedWidth=Math.max(1,Math.round(width*scale)); fittedHeight=Math.max(1,Math.round(height*scale));
        surface.measure(MeasureSpec.makeMeasureSpec(fittedWidth,MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(fittedHeight,MeasureSpec.EXACTLY));
    }
    @Override protected void onLayout(boolean changed,int l,int t,int r,int b) {
        int x=(r-l-fittedWidth)/2, y=(b-t-fittedHeight)/2;
        surface.layout(x,y,x+fittedWidth,y+fittedHeight);
    }
    private static JSONObject obj(Object... fields) {
        JSONObject o=new JSONObject();
        try { for(int i=0;i<fields.length;i+=2) o.put((String)fields[i],fields[i+1]); }
        catch (Exception e) { throw new IllegalArgumentException(e); }
        return o;
    }
    private void button(String name,boolean press) { input.send(obj("type","button","button",name,"down",press)); }
    private void absolute(float x,float y) {
        int left=(getWidth()-fittedWidth)/2, top=(getHeight()-fittedHeight)/2;
        int nx=Math.round(Math.max(0,Math.min(1,(x-left)/Math.max(1,fittedWidth)))*65535);
        int ny=Math.round(Math.max(0,Math.min(1,(y-top)/Math.max(1,fittedHeight)))*65535);
        input.send(obj("type","absolute","x",nx,"y",ny));
    }
    private void relative(float dx,float dy) {
        int x=Math.max(-32767,Math.min(32767,Math.round(dx*2)));
        int y=Math.max(-32767,Math.min(32767,Math.round(dy*2)));
        if(x!=0 || y!=0) input.send(obj("type","relative","dx",x,"dy",y));
    }
    private void scroll(float dy) {
        int amount=Math.max(-1200,Math.min(1200,Math.round(dy*4)));
        if(amount!=0) input.send(obj("type","scroll","vertical",amount,"horizontal",0));
    }
    @Override public boolean onTouchEvent(MotionEvent e) {
        if (e.getToolType(0)==MotionEvent.TOOL_TYPE_MOUSE) return mouse(e);
        int action=e.getActionMasked();
        float x=e.getX(), y=e.getY();
        if(action==MotionEvent.ACTION_DOWN) {
            down=true; multi=false; longPressed=false; lastX=startX=x; lastY=startY=y;
            if(!trackpad) { absolute(x,y); button("left",true); held=true; }
            handler.postDelayed(hold,500); return true;
        }
        if(action==MotionEvent.ACTION_POINTER_DOWN) {
            handler.removeCallbacks(hold); multi=true; scrollY=y;
            if(held) { button("left",false); held=false; }
            return true;
        }
        if(action==MotionEvent.ACTION_MOVE) {
            if(multi) { scroll(y-scrollY); scrollY=y; }
            else {
                if(Math.hypot(x-startX,y-startY)>12) handler.removeCallbacks(hold);
                if(trackpad) relative(x-lastX,y-lastY); else absolute(x,y);
            }
            lastX=x; lastY=y; return true;
        }
        if(action==MotionEvent.ACTION_UP || action==MotionEvent.ACTION_CANCEL) {
            handler.removeCallbacks(hold);
            if(held) { button("left",false); held=false; }
            else if(trackpad && !multi && !longPressed && action==MotionEvent.ACTION_UP &&
                Math.hypot(x-startX,y-startY)<16 && SystemClock.uptimeMillis()-e.getDownTime()<500) {
                button("left",true); button("left",false);
            }
            down=false; multi=false; return true;
        }
        return true;
    }
    private static final int[] BUTTON_BITS={MotionEvent.BUTTON_PRIMARY,MotionEvent.BUTTON_SECONDARY,
        MotionEvent.BUTTON_TERTIARY,MotionEvent.BUTTON_BACK,MotionEvent.BUTTON_FORWARD};
    private static final String[] BUTTON_NAMES={"left","right","middle","back","forward"};
    private int buttons;
    private boolean mouse(MotionEvent e) {
        absolute(e.getX(),e.getY());
        int now=e.getActionMasked()==MotionEvent.ACTION_CANCEL?0:e.getButtonState();
        for(int i=0;i<BUTTON_BITS.length;i++) if((now&BUTTON_BITS[i])!=(buttons&BUTTON_BITS[i]))
            button(BUTTON_NAMES[i],(now&BUTTON_BITS[i])!=0);
        buttons=now;
        if(e.getActionMasked()==MotionEvent.ACTION_SCROLL) {
            int v=Math.round(e.getAxisValue(MotionEvent.AXIS_VSCROLL)*120);
            int h=Math.round(e.getAxisValue(MotionEvent.AXIS_HSCROLL)*120);
            input.send(obj("type","scroll","vertical",v,"horizontal",h));
        }
        return true;
    }
    @Override public boolean onGenericMotionEvent(MotionEvent event) {
        if((event.getSource()&InputDevice.SOURCE_MOUSE)==InputDevice.SOURCE_MOUSE) return mouse(event);
        return super.onGenericMotionEvent(event);
    }
}