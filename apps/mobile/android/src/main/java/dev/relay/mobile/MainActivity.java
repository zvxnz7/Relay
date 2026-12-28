package dev.relay.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.OpenableColumns;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.Base64;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.widget.*;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.*;
import org.json.*;

public final class MainActivity extends Activity {
    private static final int PICK=20,SAVE=21;
    private static final int BG=0xff10151e,PANEL=0xff1a2330,TEXT=0xffe6edf7,MUTED=0xff9aaac0,BLUE=0xff387bea;
    private final Handler main=new Handler(Looper.getMainLooper());
    private final ExecutorService work=Executors.newSingleThreadExecutor();
    private final ExecutorService staging=Executors.newSingleThreadExecutor();
    private final ThreadPoolExecutor input=new ThreadPoolExecutor(1,1,0,TimeUnit.MILLISECONDS,new ArrayBlockingQueue<>(1024));
    private final Map<String,JSONObject> routes=new HashMap<>();
    private final ByteArrayOutputStream terminalBytes=new ByteArrayOutputStream();
    private LinearLayout root,body,discoveredBox;
    private TextView status,terminalText,managementText;
    private RemoteView remoteView;
    private Discovery discovery;
    private ClipboardManager clipboard;
    private File directory,pendingSave;
    private volatile long handle;
    private long connectionAttempt,terminalAttempt,viewGeneration;
    private String sessionId,pendingPickSession;
    private boolean connecting,terminalStarting;
     private String screen="devices",selected="",selectedName="",address="",invitation="",relayUrl="",ticket="",token="",libraryId="";
    private JSONObject selectedRoute;
    private boolean connected,control,clipEnabled,filesEnabled,audioEnabled,terminalActive,foreground,picking,trackpad;
    private final Runnable pickerTimeout=() -> {
        if(!foreground && picking) {
            picking=false;
            if(connected || connecting) disconnect();
            if(terminalActive || terminalStarting) stopTerminal();
        }
    };
    private String clipHash="";
    private final ClipboardManager.OnPrimaryClipChangedListener clipListener=this::pushClipboard;
    private interface Callback { void done(Object result) throws Exception; }
    private static JSONObject obj(Object... fields) {
        JSONObject o=new JSONObject();
        try { for(int i=0;i<fields.length;i+=2) o.put((String)fields[i],fields[i+1]); }
        catch(JSONException e) { throw new IllegalArgumentException(e); }
        return o;
    }
    private Object quick(JSONObject c) throws Exception { return NativeBridge.command(handle,c); }
    private void run(JSONObject c,Callback callback) { run(c,callback,null); }
    private void run(JSONObject c,Callback callback,java.util.function.Consumer<Exception> onFailure) {
        work.execute(() -> {
            try {
                Object result=quick(c);
                main.post(() -> {
                    if(isFinishing() || isDestroyed()) return;
                    try { if(callback!=null) callback.done(result); } catch(Exception e) { error(e.getMessage()); }
                });
            } catch(Exception e) { main.post(() -> {
                if(isFinishing() || isDestroyed()) return;
                if(onFailure!=null) onFailure.accept(e); else error(e.getMessage());
            }); }
        });
    }
    private void error(String text) {
        if(!isFinishing() && !isDestroyed()) Toast.makeText(this,text==null?"Relay operation failed":text,Toast.LENGTH_LONG).show();
    }
    private int dp(float n) { return Math.round(n*getResources().getDisplayMetrics().density); }
    private GradientDrawable shape(int color,int radius) {
        GradientDrawable d=new GradientDrawable(); d.setColor(color); d.setCornerRadius(dp(radius)); return d;
    }
    private TextView label(String value,int size,int color) {
        TextView t=new TextView(this); t.setText(value); t.setTextSize(size); t.setTextColor(color);
        t.setPadding(0,dp(5),0,dp(5)); return t;
    }
    private void title(String value) {
        TextView t=label(value,24,TEXT); t.setTypeface(Typeface.DEFAULT,Typeface.BOLD); body.addView(t);
    }
    private void hint(String value) { body.addView(label(value,14,MUTED)); }
    private Button button(LinearLayout parent,String value,boolean primary,Runnable action) {
        Button b=new Button(this); b.setText(value); b.setAllCaps(false); b.setTextColor(TEXT);
        b.setBackground(shape(primary?BLUE:PANEL,10)); b.setOnClickListener(v -> action.run());
        LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,dp(46)); lp.setMargins(0,dp(4),0,dp(4));
        parent.addView(b,lp); return b;
    }
    private void field(String hint,String initial,java.util.function.Consumer<String> update,boolean secret) {
        EditText e=new EditText(this); e.setSingleLine(true); e.setTextColor(TEXT); e.setHintTextColor(MUTED);
        e.setHint(hint); e.setText(initial); e.setBackground(shape(PANEL,8)); e.setPadding(dp(12),0,dp(12),0);
        if(secret) e.setInputType(129);
        LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,dp(48)); p.setMargins(0,dp(4),0,dp(4)); body.addView(e,p);
        e.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence s,int start,int count,int after) {}
            public void onTextChanged(CharSequence s,int start,int before,int count) { update.accept(s.toString()); }
            public void afterTextChanged(Editable s) {}
        });
    }
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            directory=new File(getFilesDir(),"relay");
            handle=NativeBridge.openController(new IdentityStore(this).load(),directory.getAbsolutePath());
            clipboard=(ClipboardManager)getSystemService(Context.CLIPBOARD_SERVICE);
            discovery=new Discovery(this,this::refreshDiscovery,this::error);
            show("devices"); main.post(poll);
        } catch(Throwable e) {
            TextView t=label("Relay could not start\n"+e.getMessage(),17,TEXT); t.setBackgroundColor(BG);
            t.setPadding(dp(20),dp(40),dp(20),dp(20)); setContentView(t);
        }
    }
    @Override protected void onResume() {
        super.onResume(); foreground=true;
        main.removeCallbacks(pickerTimeout);
        if(discovery!=null) discovery.start();
        if(clipboard!=null) clipboard.addPrimaryClipChangedListener(clipListener);
    }
    @Override protected void onPause() {
        foreground=false;
        if(remoteView!=null) remoteView.releaseInput();
        releaseInput();
        if(clipboard!=null) clipboard.removePrimaryClipChangedListener(clipListener);
        if(discovery!=null) discovery.stop();
        super.onPause();
    }
    @Override protected void onStop() {
        if(!picking && handle!=0) {
            if(connected || connecting) disconnect();
            if(terminalActive || terminalStarting) stopTerminal();
        } else if(picking) {
            main.removeCallbacks(pickerTimeout);
            main.postDelayed(pickerTimeout,120000);
        }
        super.onStop();
    }
    @Override protected void onDestroy() {
        main.removeCallbacksAndMessages(null);
        connectionAttempt++; terminalAttempt++; viewGeneration++;
        connected=false; connecting=false; terminalActive=false; terminalStarting=false; sessionId=null;
        if(remoteView!=null) remoteView.close();
        input.shutdownNow();
        staging.shutdownNow();
        if(handle!=0) {
            long closing=handle; handle=0;
            work.execute(() -> NativeBridge.close(closing));
        }
        work.shutdown(); super.onDestroy();
    }
    private void show(String page) {
        if(remoteView!=null) { viewGeneration++; remoteView.close(); remoteView=null; releaseInput(); }
        if(screen.equals("terminal") && !page.equals("terminal") && (terminalActive || terminalStarting)) stopTerminal();
        screen=page;
        root=new LinearLayout(this); root.setOrientation(LinearLayout.VERTICAL); root.setBackgroundColor(BG);
        HorizontalScrollView nav=new HorizontalScrollView(this); nav.setHorizontalScrollBarEnabled(false);
        LinearLayout tabs=new LinearLayout(this); tabs.setPadding(dp(8),dp(6),dp(8),dp(6));
        for(String name:new String[]{"devices","desktop","files","manage"}) {
            Button b=new Button(this); b.setText(name.substring(0,1).toUpperCase()+name.substring(1));
            b.setAllCaps(false); b.setTextColor(TEXT); b.setBackground(shape(screen.equals(name)?BLUE:PANEL,9));
            LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-2,dp(40)); p.setMargins(dp(3),0,dp(3),0);
            tabs.addView(b,p); b.setOnClickListener(v -> show(name));
        }
        nav.addView(tabs); root.addView(nav);
        status=label(connected?"Connected · "+selectedName:"Disconnected",13,MUTED);
        status.setPadding(dp(14),dp(4),dp(14),dp(4)); root.addView(status);
        if(page.equals("desktop") && connected) desktop();
        else {
            ScrollView scroll=new ScrollView(this);
            body=new LinearLayout(this); body.setOrientation(LinearLayout.VERTICAL); body.setPadding(dp(16),dp(10),dp(16),dp(24));
            scroll.addView(body); root.addView(scroll,new LinearLayout.LayoutParams(-1,0,1));
            switch(page) {
                case "devices": devices(); break;
                case "desktop": desktopSetup(); break;
                case "files": files(); break;
                case "manage": manage(); break;
                case "terminal": terminal(); break;
            }
        }
        setContentView(root);
    }
    private JSONObject routeFromFields() {
        JSONObject internet=null;
        if(!relayUrl.trim().isEmpty() || !ticket.trim().isEmpty()) {
            internet=obj("relayUrl",relayUrl.trim(),"ticket",ticket.trim());
            if(!token.isEmpty()) try { internet.put("relayToken",token); } catch(JSONException e) { throw new IllegalArgumentException(e); }
        }
        JSONObject route=obj();
        try {
            if(!address.trim().isEmpty()) route.put("address",address.trim());
            if(internet!=null) route.put("internet",internet);
        } catch(JSONException e) { throw new IllegalArgumentException(e); }
        return route;
    }
    private void devices() {
        title("Devices"); hint("Pair once using a host invitation or compare the codes on both devices.");
        hint("Trusted devices");
        LinearLayout saved=new LinearLayout(this); saved.setOrientation(LinearLayout.VERTICAL); body.addView(saved);
        run(obj("kind","devices"), result -> {
            JSONArray list=(JSONArray)result;
            if(list.length()==0) { saved.addView(label("No trusted devices yet.",14,MUTED)); return; }
            for(int i=0;i<list.length();i++) {
                JSONObject d=list.getJSONObject(i);
                String id=d.getString("id"), name=d.optString("name","Device");
                JSONObject route=routes.get(id);
                if(discovery!=null) for(Discovery.Entry entry:discovery.entries().values())
                    if(entry.id.equalsIgnoreCase(id)) route=obj("address",entry.address);
                final JSONObject chosen=route;
                button(saved,name+"  ·  "+d.optString("os"),false,() -> choose(id,name,chosen));
                button(saved,"Use entered route · "+name,false,() -> {
                    JSONObject entered=routeFromFields(); if(entered.length()==0) { error("Enter an address or internet ticket first"); return; }
                    routes.put(id,entered); choose(id,name,entered);
                });
            }
        });
        hint("Nearby devices · unverified");
        discoveredBox=new LinearLayout(this); discoveredBox.setOrientation(LinearLayout.VERTICAL); body.addView(discoveredBox);
        refreshDiscovery();
        hint("Pair a host");
        field("Address, e.g. 192.168.1.10:51821",address,s -> address=s,false);
        field("Self-hosted relay URL (optional)",relayUrl,s -> relayUrl=s,false);
        field("Internet ticket (optional)",ticket,s -> ticket=s,false);
        field("Relay access token (optional)",token,s -> token=s,true);
        field("Host invitation (optional)",invitation,s -> invitation=s,false);
        button(body,"Pair with invitation",true,() -> {
            JSONObject route=routeFromFields(); String invite=invitation.trim();
            if(invite.isEmpty()) { error("Enter the host invitation first"); return; }
            run(obj("kind","pairInvitation","invitation",invite,"route",route), result -> {
                String id=(String)result; routes.put(id,route); invitation=""; choose(id,"Paired host",route);
            });
        });
        button(body,"Compare pairing codes",false,() -> {
            JSONObject route=routeFromFields();
            run(obj("kind","pairStart","route",route), result -> {
                JSONObject p=(JSONObject)result;
                new AlertDialog.Builder(this).setTitle("Compare pairing codes")
                    .setMessage("Confirm only if the host displays the same code.\n\n"+p.getString("code"))
                    .setPositiveButton("Codes match",(d,w) -> run(obj("kind","pairConfirm"),r -> {
                        String id=(String)r; routes.put(id,route); choose(id,"Paired host",route);
                    }))
                    .setNegativeButton("Cancel",(d,w) -> run(obj("kind","pairCancel"),null))
                    .setOnCancelListener(d -> run(obj("kind","pairCancel"),null)).show();
            });
        });
        if(!selected.isEmpty()) button(body,"Forget selected device",false,() ->
            new AlertDialog.Builder(this).setMessage("Remove trust for "+selectedName+"?")
                .setPositiveButton("Forget",(d,w) -> {
                    String forgotten=selected;
                    if(connected || connecting) disconnect();
                    if(terminalActive || terminalStarting) stopTerminal();
                    run(obj("kind","forget","id",forgotten),r -> {
                        routes.remove(forgotten);
                        if(selected.equals(forgotten)) {
                            selected=""; selectedName=""; selectedRoute=null;
                            control=false; clipEnabled=false; filesEnabled=false; audioEnabled=false;
                        }
                        show("devices");
                    });
                }).setNegativeButton("Cancel",null).show());
    }
    private void refreshDiscovery() {
        if(discoveredBox==null || discovery==null || !screen.equals("devices")) return;
        discoveredBox.removeAllViews();
        if(discovery.entries().isEmpty()) discoveredBox.addView(label("No hosts discovered. You can enter an address.",13,MUTED));
        for(Discovery.Entry e:discovery.entries().values())
            button(discoveredBox,e.name+"  ·  "+e.address,false,() -> { address=e.address; show("devices"); });
    }
    private void choose(String id,String name,JSONObject route) {
        if(!selected.equals(id)) {
            if(connected || connecting) disconnect();
            if(terminalActive || terminalStarting) stopTerminal();
            control=false; clipEnabled=false; filesEnabled=false; audioEnabled=false;
        }
        selected=id; selectedName=name; selectedRoute=route==null?routes.get(id):route;
        show("desktop");
    }
    private Object route() { return selectedRoute==null?JSONObject.NULL:selectedRoute; }
    private JSONObject manageCommand(Object request) {
        return obj("kind","manage","id",selected,"route",route(),"request",request);
    }
    private void desktopSetup() {
        title("Remote desktop");
        if(selected.isEmpty()) { hint("Select a trusted device first."); button(body,"Open devices",true,() -> show("devices")); return; }
        hint("Host · "+selectedName);
        check("Allow keyboard and pointer",control,v -> control=v);
        check("Synchronize clipboard while Relay is visible",clipEnabled,v -> clipEnabled=v);
        check("Allow file exchange",filesEnabled,v -> filesEnabled=v);
        check("Play host audio",audioEnabled,v -> audioEnabled=v);
        button(body,"Connect securely",true,() -> {
            if(connecting || connected || !foreground) return;
            long attempt=++connectionAttempt; connecting=true;
            JSONObject options=obj("control",control,"clipboard",clipEnabled,"files",filesEnabled,"audio",audioEnabled);
            run(obj("kind","connect","id",selected,"route",route(),"options",options),r -> {
                if(attempt!=connectionAttempt) return;
                if(!foreground) { disconnect(); return; }
                connecting=false;
                try {
                    sessionId=((JSONObject)r).getString("sessionId");
                    JSONObject s=(JSONObject)quick(obj("kind","status"));
                    if(!s.optBoolean("connected")) throw new IOException("Desktop connection closed");
                    connected=true; clipHash="";
                    control=s.optBoolean("control"); clipEnabled=s.optBoolean("clipboard");
                    filesEnabled=s.optBoolean("files"); audioEnabled=s.optBoolean("audio");
                    show("desktop"); if(clipEnabled) pushClipboard();
                } catch(Exception failure) { disconnect(); throw failure; }
            },failure -> {
                if(attempt==connectionAttempt) { connecting=false; error(failure.getMessage()); }
            });
        });
    }
    private void check(String text,boolean initial,java.util.function.Consumer<Boolean> action) {
        CheckBox c=new CheckBox(this); c.setText(text); c.setTextColor(TEXT); c.setChecked(initial);
        c.setOnCheckedChangeListener((b,v) -> action.accept(v)); body.addView(c);
    }
    private void desktop() {
        try {
            JSONObject s=(JSONObject)quick(obj("kind","status"));
            long generation=++viewGeneration;
            remoteView=new RemoteView(this,handle,sessionId,s.getInt("width"),s.getInt("height"),s.optBoolean("audio"),this::sendInput,
                message -> main.post(() -> {
                    if(connected && generation==viewGeneration) { error(message); disconnect(); show("desktop"); }
                }));
            remoteView.setTrackpad(trackpad);
            root.addView(remoteView,new LinearLayout.LayoutParams(-1,0,1));
            LinearLayout controls=new LinearLayout(this); controls.setPadding(dp(6),dp(4),dp(6),dp(4)); root.addView(controls);
            compact(controls,trackpad?"Trackpad ✓":"Touch",() -> { trackpad=!trackpad; show("desktop"); });
            compact(controls,"Keyboard",this::keyboard);
            compact(controls,"Disconnect",() -> { disconnect(); show("desktop"); });
        } catch(Exception e) { error(e.getMessage()); disconnect(); }
    }
    private void compact(LinearLayout parent,String text,Runnable action) {
        Button b=new Button(this); b.setText(text); b.setAllCaps(false); b.setTextColor(TEXT);
        b.setBackground(shape(PANEL,8)); b.setOnClickListener(v -> action.run());
        LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(0,dp(44),1); p.setMargins(dp(3),0,dp(3),0); parent.addView(b,p);
    }
    private void disconnect() {
        connectionAttempt++; connecting=false; connected=false; sessionId=null;
        if(remoteView!=null) { viewGeneration++; remoteView.close(); remoteView=null; }
        if(handle!=0) run(obj("kind","disconnect"),null);
    }
    private void inputFailure(String id,Exception failure) {
        if(connected && id.equals(sessionId)) { error(failure.getMessage()); disconnect(); show("desktop"); }
    }
    private void releaseInput() {
        String id=sessionId;
        if(!connected || !control || handle==0 || id==null) return;
        try { input.execute(() -> { try { quick(obj("kind","releaseInput","sessionId",id)); }
            catch(Exception e) { main.post(() -> inputFailure(id,e)); }
        }); } catch(RejectedExecutionException e) { disconnect(); }
    }
    private void sendInput(JSONObject event) {
        String id=sessionId;
        if(!connected || !control || handle==0 || id==null) return;
        try {
            input.execute(() -> { try { quick(obj("kind","input","sessionId",id,"input",event)); }
                catch(Exception e) { main.post(() -> inputFailure(id,e)); } });
        } catch(RejectedExecutionException e) { main.post(() -> inputFailure(id,new IOException("Input queue full"))); }
    }
    private void key(int usage,boolean down) { if(usage!=0) sendInput(obj("type","key","usage",usage,"down",down)); }
    @Override public boolean onKeyDown(int code,KeyEvent e) {
        int usage=Hid.usage(code);
        if(connected && control && screen.equals("desktop") && usage!=0 && e.isFromSource(InputDevice.SOURCE_KEYBOARD)) {
            if(e.getRepeatCount()==0) key(usage,true); return true;
        }
        return super.onKeyDown(code,e);
    }
    @Override public boolean onKeyUp(int code,KeyEvent e) {
        int usage=Hid.usage(code);
        if(connected && control && screen.equals("desktop") && usage!=0 && e.isFromSource(InputDevice.SOURCE_KEYBOARD)) {
            key(usage,false); return true;
        }
        return super.onKeyUp(code,e);
    }
    private void keyboard() {
        if(!control) { error("Remote keyboard control is disabled"); return; }
        EditText text=new EditText(this); text.setHint("Type text to send"); text.setSingleLine(false);
        new AlertDialog.Builder(this).setTitle("Remote keyboard").setView(text)
            .setPositiveButton("Type",(d,w) -> {
                String value=text.getText().toString();
                if(value.length()>128) { error("Send up to 128 characters at once"); return; }
                ArrayList<int[]> keys=new ArrayList<>();
                for(char c:value.toCharArray()) { int[] k=Hid.ascii(c); if(k==null) { error("Use the shared clipboard for non-US characters"); return; } keys.add(k); }
                for(int[] k:keys) { if(k[1]!=0) key(0xe1,true); key(k[0],true); key(k[0],false); if(k[1]!=0) key(0xe1,false); }
            }).setNegativeButton("Cancel",null).setNeutralButton("Special keys",(d,w) -> specialKeys()).show();
    }
    private void specialKeys() {
        String[] names={"Escape","Tab","Enter","Backspace","Ctrl+C","Ctrl+V","Alt+Tab","Ctrl+Alt+Delete"};
        int[][] keys={{0x29},{0x2b},{0x28},{0x2a},{0xe0,6},{0xe0,0x19},{0xe2,0x2b},{0xe0,0xe2,0x4c}};
        new AlertDialog.Builder(this).setItems(names,(d,i) -> {
            for(int k:keys[i]) key(k,true);
            for(int j=keys[i].length-1;j>=0;j--) key(keys[i][j],false);
        }).show();
    }
    private void files() {
        title("Files");
        if(!connected || !filesEnabled) { hint("Connect a desktop with file exchange enabled to browse its shared libraries."); return; }
        button(body,"Send a file",true,() -> {
            pendingPickSession=sessionId; picking=true; Intent i=new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*").addCategory(Intent.CATEGORY_OPENABLE);
            startActivityForResult(i,PICK);
        });
        button(body,"Browse shared libraries",false,() -> libraryRequest(sessionId,obj("kind","list")));
        hint("Received files");
        File[] received=new File(directory,"inbox").listFiles();
        if(received==null || received.length==0) hint("No files received yet.");
        else for(File f:received) if(f.isFile()) button(body,"Save  "+f.getName(),false,() -> saveFile(f));
    }
    private void showLibrary(JSONObject event) throws Exception {
        String kind=event.optString("kind");
        String eventSession=sessionId;
        if(kind.equals("libraries") && screen.equals("files") && eventSession!=null) {
            JSONArray a=event.getJSONArray("libraries"); String[] names=new String[a.length()];
            for(int i=0;i<a.length();i++) names[i]=a.getJSONObject(i).getString("name");
            new AlertDialog.Builder(this).setTitle("Shared libraries").setItems(names,(d,i) -> {
                try { browse(eventSession,a.getJSONObject(i).getString("id"),"",0); } catch(Exception e) { error(e.getMessage()); }
            }).show();
        } else if(kind.equals("page") && screen.equals("files") && eventSession!=null) {
            JSONArray a=event.getJSONObject("page").getJSONArray("entries"); String[] names=new String[a.length()];
            for(int i=0;i<a.length();i++) {
                JSONObject f=a.getJSONObject(i); names[i]=(f.optBoolean("directory")?"Folder · ":"File · ")+f.optString("path");
            }
            String lib=libraryId;
            AlertDialog.Builder dialog=new AlertDialog.Builder(this).setTitle("Shared files").setItems(names,(d,i) -> {
                try {
                    JSONObject f=a.getJSONObject(i); String path=f.getString("path");
                    if(f.getBoolean("directory")) browse(eventSession,lib,path,0);
                    else new AlertDialog.Builder(this).setMessage("Download "+path+"?")
                        .setPositiveButton("Download",(dd,w) -> libraryRequest(eventSession,obj("kind","download","id",lib,"path",path)))
                        .setNegativeButton("Cancel",null).show();
                } catch(Exception e) { error(e.getMessage()); }
            });
            if(event.getJSONObject("page").optInt("total")>a.length())
                dialog.setNeutralButton("Next page",(d,w) -> browse(eventSession,lib,libraryPath,libraryOffset+a.length()));
            dialog.show();
        } else if(kind.equals("libraryError")) error(event.optString("message"));
        else if(kind.equals("downloaded") || kind.equals("receivedFile")) { error("File received in Relay inbox"); if(screen.equals("files")) show("files"); }
        else if(kind.equals("transfer")) error(event.optString("message"));
    }
    private String libraryPath="";
    private int libraryOffset;
    private void libraryRequest(String session,Object request) {
        if(!connected || !filesEnabled || session==null || !session.equals(sessionId)) return;
        run(obj("kind","library","sessionId",session,"request",request),null);
    }
    private void browse(String session,String id,String path,int offset) {
        if(session==null || !session.equals(sessionId)) return;
        libraryId=id; libraryPath=path; libraryOffset=offset;
        libraryRequest(session,obj("kind","browse","id",id,"path",path,"offset",offset));
    }
    private void saveFile(File f) {
        pendingSave=f; picking=true;
        Intent i=new Intent(Intent.ACTION_CREATE_DOCUMENT).setType("application/octet-stream").addCategory(Intent.CATEGORY_OPENABLE);
        i.putExtra(Intent.EXTRA_TITLE,f.getName()); startActivityForResult(i,SAVE);
    }
    @Override protected void onActivityResult(int request,int result,Intent data) {
        super.onActivityResult(request,result,data); picking=false;
        String uploadSession=pendingPickSession;
        if(request==PICK) pendingPickSession=null;
        if(result!=RESULT_OK || data==null || data.getData()==null) return;
        Uri uri=data.getData();
        if(request==PICK && uploadSession!=null && uploadSession.equals(sessionId)) staging.execute(() -> {
            try {
                String name=fileName(uri);
                quick(obj("kind","validateFileName","name",name));
                File out=new File(new File(directory,"outbox"),name);
                boolean created=false;
                try {
                    try(InputStream in=getContentResolver().openInputStream(uri)) {
                        if(in==null) throw new IOException("File is unavailable");
                        try(OutputStream dest=Files.newOutputStream(out.toPath(),StandardOpenOption.CREATE_NEW,StandardOpenOption.WRITE)) {
                            created=true;
                            copy(in,dest,1024L*1024*1024);
                        }
                    }
                    quick(obj("kind","upload","sessionId",uploadSession,"name",name));
                } catch(Exception failure) {
                    if(created) {
                        try { Files.deleteIfExists(out.toPath()); }
                        catch(IOException cleanup) { throw new IOException(failure.getMessage()+"; could not remove staged copy: "+cleanup.getMessage(),failure); }
                    }
                    throw failure;
                }
            } catch(Exception e) { main.post(() -> error(e.getMessage())); }
        });
        if(request==SAVE && pendingSave!=null) {
            File source=pendingSave; pendingSave=null;
            staging.execute(() -> { try(InputStream in=new FileInputStream(source); OutputStream out=getContentResolver().openOutputStream(uri)) {
                copy(in,out,1024L*1024*1024);
            } catch(Exception e) { main.post(() -> error(e.getMessage())); } });
        }
    }
    private String fileName(Uri uri) {
        try(Cursor c=getContentResolver().query(uri,new String[]{OpenableColumns.DISPLAY_NAME},null,null,null)) {
            if(c!=null && c.moveToFirst()) return c.getString(0);
        }
        throw new IllegalArgumentException("File has no display name");
    }
    private static void copy(InputStream in,OutputStream out,long max) throws IOException {
        if(in==null || out==null) throw new IOException("File is unavailable");
        byte[] buf=new byte[65536]; long n=0; int count;
        while((count=in.read(buf))!=-1) { n+=count; if(n>max) throw new IOException("File exceeds the size limit"); out.write(buf,0,count); }
    }
    private void manage() {
        title("System management");
        if(selected.isEmpty()) { hint("Select a trusted device first."); button(body,"Open devices",true,() -> show("devices")); return; }
        hint("Host · "+selectedName);
        button(body,"Refresh system monitor",true,() -> requestManagement("monitor"));
        button(body,"Power capabilities",false,() -> requestManagement("powerCapabilities"));
        button(body,"Schedule power action",false,() -> {
            String[] actions={"Lock","Sleep","Hibernate","Restart","Shutdown"};
            new AlertDialog.Builder(this).setTitle("Power action").setItems(actions,(d,i) ->
                new AlertDialog.Builder(this).setMessage("Schedule "+actions[i]+" in 10 seconds on "+selectedName+"?")
                    .setPositiveButton("Schedule",(dd,w) -> run(manageCommand(obj("schedulePower",
                        obj("action",actions[i].toLowerCase(java.util.Locale.ROOT),"delaySeconds",10))),r -> displayManagement(r)))
                    .setNegativeButton("Cancel",null).show()).show();
        });
        button(body,"Scheduled power actions",false,() -> requestManagement("scheduledPower"));
        button(body,"Open terminal",false,() -> show("terminal"));
        managementText=label("Choose an operation to view its result.",13,MUTED); managementText.setTypeface(Typeface.MONOSPACE); body.addView(managementText);
    }
    private void requestManagement(String request) { run(manageCommand(request),this::displayManagement); }
    private void displayManagement(Object result) throws Exception {
        if(screen.equals("manage") && managementText!=null) managementText.setText(((JSONObject)result).toString(2));
    }
    private void terminal() {
        title("Remote terminal"); hint("Host · "+selectedName+" · terminal output is shown as text.");
        if(!terminalActive) button(body,terminalStarting?"Starting terminal…":"Start authorized terminal",true,() -> {
            if(terminalStarting || !foreground || selected.isEmpty()) return;
            long attempt=++terminalAttempt; terminalStarting=true;
            run(obj("kind","terminalStart","id",selected,"route",route(),
                "shell","default","rows",30,"cols",80),r -> {
                    if(attempt!=terminalAttempt) return;
                    if(!foreground) { stopTerminal(); return; }
                    terminalStarting=false; terminalActive=true; terminalBytes.reset(); show("terminal");
                },failure -> {
                    if(attempt==terminalAttempt) { terminalStarting=false; error(failure.getMessage()); }
                });
        });
        else {
            terminalText=label("",13,TEXT); terminalText.setTypeface(Typeface.MONOSPACE); body.addView(terminalText);
            EditText command=new EditText(this); command.setHint("Command"); command.setTextColor(TEXT); body.addView(command);
            button(body,"Send",true,() -> { String line=command.getText().toString(); command.setText(""); run(obj("kind","terminalInput","data",line+"\r"),null); });
            button(body,"Interrupt",false,() -> run(obj("kind","terminalInput","data","\u0003"),null));
            button(body,"Close terminal",false,() -> { stopTerminal(); show("manage"); });
        }
        button(body,"Back to management",false,() -> show("manage"));
    }
    private void stopTerminal() {
        terminalAttempt++; terminalStarting=false; terminalActive=false;
        if(handle!=0) run(obj("kind","terminalStop"),null);
    }
    private final Runnable poll=new Runnable() {
        @Override public void run() {
            if(handle==0) return;
            if(foreground) try {
                if(connected) {
                    JSONObject s=(JSONObject)quick(obj("kind","status"));
                    if(!s.optBoolean("connected")) { disconnect(); error(s.optString("detail")); show(screen); }
                    else if(status!=null) status.setText(s.optString("detail"));
                    for(int i=0;i<8;i++) {
                        Object next=quick(obj("kind","poll")); if(!(next instanceof JSONObject)) break;
                        JSONObject e=(JSONObject)next; String kind=e.optString("kind");
                        if(kind.equals("clipboardText") || kind.equals("clipboardImage")) applyClipboard(e);
                        else showLibrary(e);
                    }
                }
                if(terminalActive) for(int i=0;i<16;i++) {
                    Object next=quick(obj("kind","terminalPoll")); if(!(next instanceof JSONObject)) break;
                    JSONObject e=(JSONObject)next;
                    if(e.optString("kind").equals("ended")) { terminalActive=false; error(e.optString("detail")); if(screen.equals("terminal")) show("terminal"); break; }
                    byte[] data=Base64.decode(e.getString("data"),Base64.DEFAULT);
                    if(terminalBytes.size()+data.length>131072) terminalBytes.reset();
                    terminalBytes.write(data);
                    if(screen.equals("terminal") && terminalText!=null)
                        terminalText.setText(new String(terminalBytes.toByteArray(),StandardCharsets.UTF_8).replaceAll("\u001B\\[[0-9;?]*[ -/]*[@-~]","").replace("\r",""));
                }
            } catch(Exception e) { error(e.getMessage()); }
            main.postDelayed(this,250);
        }
    };
    private void pushClipboard() {
        if(!foreground || !connected || !clipEnabled || clipboard==null || sessionId==null) return;
        try {
            ClipData clip=clipboard.getPrimaryClip();
            if(clip==null || clip.getItemCount()==0) return;
            ClipData.Item item=clip.getItemAt(0);
            if(item.getText()!=null) {
                String value=item.getText().toString(), hash="t:"+value.hashCode();
                if(!hash.equals(clipHash) && value.getBytes(StandardCharsets.UTF_8).length<=4194304) {
                    clipHash=hash; quick(obj("kind","clipboardText","sessionId",sessionId,"text",value));
                }
            } else if(item.getUri()!=null) {
                BitmapFactory.Options opts=new BitmapFactory.Options(); opts.inJustDecodeBounds=true;
                try(InputStream in=getContentResolver().openInputStream(item.getUri())) { BitmapFactory.decodeStream(in,null,opts); }
                if(opts.outWidth<=0 || opts.outHeight<=0) return;
                int sample=1; while((long)(opts.outWidth/sample)*(opts.outHeight/sample)>1048576) sample*=2;
                opts.inJustDecodeBounds=false; opts.inSampleSize=sample;
                Bitmap image; try(InputStream in=getContentResolver().openInputStream(item.getUri())) { image=BitmapFactory.decodeStream(in,null,opts); }
                if(image==null) return;
                int w=image.getWidth(),h=image.getHeight(); int[] pixels=new int[w*h]; image.getPixels(pixels,0,w,0,0,w,h);
                byte[] rgba=new byte[pixels.length*4];
                for(int i=0;i<pixels.length;i++) { int p=pixels[i],n=i*4; rgba[n]=(byte)(p>>16); rgba[n+1]=(byte)(p>>8); rgba[n+2]=(byte)p; rgba[n+3]=(byte)(p>>24); }
                String hash="i:"+java.util.Arrays.hashCode(rgba);
                if(!hash.equals(clipHash)) { clipHash=hash; quick(obj("kind","clipboardImage","sessionId",sessionId,"width",w,"height",h,"rgba",Base64.encodeToString(rgba,Base64.NO_WRAP))); }
            }
        } catch(Exception e) { error("Clipboard unavailable: "+e.getMessage()); }
    }
    private void applyClipboard(JSONObject e) throws Exception {
        if(!foreground || !clipEnabled) return;
        if(e.optString("kind").equals("clipboardText")) {
            String text=e.getString("text"); clipHash="t:"+text.hashCode();
            clipboard.setPrimaryClip(ClipData.newPlainText("Relay",text));
        } else {
            int w=e.getInt("width"),h=e.getInt("height"); byte[] rgba=Base64.decode(e.getString("rgba"),Base64.DEFAULT);
            if(w<=0 || h<=0 || (long)w*h*4!=rgba.length || rgba.length>4194304) throw new IOException("Invalid clipboard image");
            int[] pixels=new int[w*h];
            for(int i=0;i<pixels.length;i++) { int n=i*4; pixels[i]=((rgba[n+3]&255)<<24)|((rgba[n]&255)<<16)|((rgba[n+1]&255)<<8)|(rgba[n+2]&255); }
            Bitmap image=Bitmap.createBitmap(pixels,w,h,Bitmap.Config.ARGB_8888);
            try(FileOutputStream out=new FileOutputStream(new File(getCacheDir(),"clipboard.png"))) { image.compress(Bitmap.CompressFormat.PNG,100,out); }
            clipHash="i:"+java.util.Arrays.hashCode(rgba);
            clipboard.setPrimaryClip(ClipData.newUri(getContentResolver(),"Relay image",ClipboardProvider.URI));
        }
    }
}