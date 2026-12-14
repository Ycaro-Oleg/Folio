import javax.swing.*;
import javax.swing.border.EmptyBorder;
import java.awt.*;
import java.awt.event.*;
import java.awt.geom.*;
import java.awt.image.BufferedImage;
import javax.imageio.ImageIO;
import java.nio.file.*;
import java.io.*;
import java.util.*;
import java.util.List;
import static java.nio.charset.StandardCharsets.UTF_8;

public class Board extends JPanel {
 static final Color ink=new Color(0x212b33), muted=new Color(0x606e78), teal=new Color(0x006e61), mint=new Color(0xdaf1e9), paper=new Color(0xf8f9f7);
 static BufferedImage logo(){
  BufferedImage i=new BufferedImage(36,36,2);Graphics2D g=i.createGraphics();smooth(g);
  g.setColor(teal);g.fillRoundRect(0,0,36,36,12,12);g.setColor(Color.WHITE);
  g.fillPolygon(new int[]{9,28,24,9},new int[]{8,8,14,14},4);
  g.setColor(new Color(0x9ae2bd));g.fillPolygon(new int[]{9,22,9},new int[]{17,17,29},3);g.dispose();return i;
 }
 static Font font(int size,boolean bold){return new Font("Segoe UI",bold?1:0,size);}
 static void smooth(Graphics2D g){g.setRenderingHint(RenderingHints.KEY_ANTIALIASING,RenderingHints.VALUE_ANTIALIAS_ON);g.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING,RenderingHints.VALUE_TEXT_ANTIALIAS_ON);}
 static class Card implements Serializable {
  static final long serialVersionUID=1;
  String id=UUID.randomUUID().toString(), role,task,provider,out="";
  double x,y;
  Set<String> to=new LinkedHashSet<>();
  Card(String r,String t,String p,double a,double b){role=r;task=t;provider=p;x=a;y=b;}
  boolean note(){return provider.isEmpty();}
  int h(){return note()?154:206;}
  boolean hit(double a,double b){return a>=x&&b>=y&&a<=x+258&&b<=y+h();}
 }
 static class Page implements Serializable {
  static final long serialVersionUID=1;
  String name,folder,id=UUID.randomUUID().toString();
  double dx=0,dy=0,z=1;
  ArrayList<Card> cards=new ArrayList<>();
  ArrayList<Path2D.Double> strokes=new ArrayList<>();
  Page(String f,String n){folder=f;name=n;}
 }
 static class Book implements Serializable {
  static final long serialVersionUID=1;
  ArrayList<Page> pages=new ArrayList<>();
  int index;
  void merge(String from,String into){
   Set<String> names=new HashSet<>();
   for(Page p:pages)if(p.folder.equals(into))names.add(p.name);
   for(Page p:pages)if(p.folder.equals(from)){
    String n=p.name;int i=2;while(!names.add(p.name))p.name=n+" ("+(i++)+")";
    p.folder=into;
   }
  }
  Book(){
   Page p=new Page("Studio","First sketch");pages.add(p);
   Card a=new Card("Project brief","Design a quiet place to think.\n\nDouble-click to edit this brief.","",55,92);
   Card b=new Card("Planner","Turn the brief into three small steps.","Offline echo",380,92);
   Card c=new Card("Reviewer","Check the plan for missing details.","Offline echo",380,371);
   a.to.add(b.id);b.to.add(c.id);Collections.addAll(p.cards,a,b,c);
  }
 }
 static byte[] bytes(Object o)throws Exception{
  var b=new ByteArrayOutputStream();try(var s=new ObjectOutputStream(b)){s.writeObject(o);}return b.toByteArray();
 }
 static Object decode(byte[] b)throws Exception{
  try(var s=new ObjectInputStream(new ByteArrayInputStream(b))){
   s.setObjectInputFilter(ObjectInputFilter.Config.createFilter("maxdepth=40;maxbytes=100000000;Board$*;java.base/*;java.awt.geom.Path2D*;!*"));
   return s.readObject();
  }
 }
 static Path home=Path.of("data").toAbsolutePath(), file;
 static java.nio.channels.FileChannel lock;
 Book book; Page page; Card selected,source,hover,running;
 String tool="Move"; JLabel status=new JLabel(),heading=new JLabel(),zoom=new JLabel();
 JPanel list=new JPanel(),tools=new JPanel(new FlowLayout(FlowLayout.LEFT,4,6));
 Surface surface=new Surface();
 Deque<byte[]> undo=new ArrayDeque<>();
 boolean busy; volatile Process process;volatile boolean cancelled;
 Map<String,List<String>> commands=new LinkedHashMap<>();
 static class Button extends JButton {
  boolean active;float fade;
  javax.swing.Timer motion;
  Button(String name,Runnable action){
   super(name);setCursor(Cursor.getPredefinedCursor(12));setFont(font(13,true));setForeground(ink);
   setContentAreaFilled(false);setFocusPainted(false);setBorder(new EmptyBorder(10,10,10,10));setOpaque(false);
   addActionListener(e->action.run());
   motion=new javax.swing.Timer(15,e->{float v=getModel().isRollover()?1:0;fade+=(v-fade)*.35f;if(Math.abs(v-fade)<.04){fade=v;motion.stop();}repaint();});
   getModel().addChangeListener(e->{if(!motion.isRunning())motion.start();});
  }
  protected void paintComponent(Graphics gr){
   Graphics2D g=(Graphics2D)gr.create();smooth(g);boolean down=getModel().isPressed();
   if(down)g.translate(0,1);
   g.setColor(active?(down?teal.darker():new Color(0,110+(int)(fade*20),97+(int)(fade*16))):new Color(0,100,85,down?55:(int)(fade*32)));
   g.fillRoundRect(1,1,getWidth()-2,getHeight()-2,14,14);
   if(hasFocus()){g.setColor(active?mint:teal);g.drawRoundRect(3,3,getWidth()-7,getHeight()-7,11,11);}
   super.paintComponent(g);g.dispose();
  }
  void on(boolean b){active=b;setForeground(b?Color.WHITE:ink);repaint();}
 }
 static void pad(JComponent c,int v,int h){c.setBorder(new EmptyBorder(v,h,v,h));}
 void info(String s){status.setText(s);}
 void save(){
  try{
   Path tmp=home.resolve("next.tmp");byte[] data=bytes(book);
   if(data.length>90000000)throw new IOException("Storage limit reached");
   Files.write(tmp,data);
   if(Files.exists(file))Files.copy(file,home.resolve("previous.bin"),StandardCopyOption.REPLACE_EXISTING);
   Files.move(tmp,file,StandardCopyOption.REPLACE_EXISTING,StandardCopyOption.ATOMIC_MOVE);
   info("Saved locally");
  }catch(Exception e){info("SAVE FAILED  "+e.getMessage());}
 }
 void mark(){try{undo.push(bytes(page));if(undo.size()>35)undo.removeLast();}catch(Exception e){throw new RuntimeException(e);}}
 void back(){if(busy||undo.isEmpty())return;try{page=(Page)decode(undo.pop());book.pages.set(book.index,page);reset();save();}catch(Exception e){info(e.toString());}}
 void reset(){selected=source=hover=null;mode("Move");surface.repaint();}
 void open(Page p){if(busy)return;page=p;book.index=book.pages.indexOf(p);undo.clear();reset();sidebar();save();}
 String ask(String title,String def){String s=JOptionPane.showInputDialog(this,title,def);return s==null?"":s.strip();}
 void addPage(boolean folder){
  if(busy)return;String f=folder?ask("New folder name",""):page.folder;if(f.isBlank())return;
  if(folder&&book.pages.stream().anyMatch(p->p.folder.equals(f))){info("Folder already exists");return;}
  String n=ask("Board name","Untitled");if(n.isBlank())return;
  Page p=new Page(f,n);book.pages.add(p);open(p);
 }
 void merge(){
  if(busy)return;
  Object[] options=book.pages.stream().map(p->p.folder).distinct().filter(f->!f.equals(page.folder)).toArray();
  if(options.length==0){info("Create another folder first");return;}
  String f=(String)JOptionPane.showInputDialog(this,"Move all boards from "+page.folder+" into","Merge folders",3,null,options,options[0]);
  if(f!=null){book.merge(page.folder,f);open(page);}
 }
 void sidebar(){
  list.removeAll();heading.setText(page.name);
  for(String f:book.pages.stream().map(p->p.folder).distinct().toList()){
   JLabel l=new JLabel(f.toUpperCase(Locale.ROOT));l.setFont(font(11,true));l.setForeground(muted);pad(l,12,12);list.add(l);
   for(Page p:book.pages)if(p.folder.equals(f)){
    Button b=new Button(p.name,()->open(p));b.on(p==page);b.setMaximumSize(new Dimension(190,39));b.setHorizontalAlignment(2);list.add(b);
   }
  }
  list.revalidate();list.repaint();
 }
 void mode(String name){
  tool=name;source=null;
  for(Component c:tools.getComponents())if(c instanceof Button b)b.on(name.equals(b.getText()));
  info(switch(name){case "Link"->"Click source, then destination  ·  Repeat to unlink";case "Erase"->"Drag over ink to remove strokes";case "Pen"->"Draw freely  ·  Ctrl+Z to undo";default->"Drag empty space to pan  ·  Wheel to zoom  ·  Double-click to edit";});
  surface.repaint();
 }
 Board(Book book){
  this.book=book;page=book.pages.get(book.index);providers();
  setLayout(new BorderLayout());setBackground(Color.WHITE);
  JPanel left=new JPanel(new BorderLayout());left.setPreferredSize(new Dimension(215,0));left.setBackground(Color.WHITE);pad(left,15,13);
  JPanel brand=new JPanel(new GridLayout(0,1,0,5));brand.setOpaque(false);
  JLabel title=new JLabel(" Folio",new ImageIcon(logo()),0);title.setFont(font(26,true));title.setForeground(teal);brand.add(title);
  brand.add(new Button("+   New board",()->addPage(false)));left.add(brand,"North");
  list.setLayout(new BoxLayout(list,BoxLayout.Y_AXIS));list.setBackground(Color.WHITE);
  JScrollPane scroll=new JScrollPane(list);scroll.setBorder(null);scroll.getViewport().setBackground(Color.WHITE);left.add(scroll);
  JPanel bottom=new JPanel(new GridLayout(0,1));bottom.setOpaque(false);
  bottom.add(new Button("+  New folder",()->addPage(true)));bottom.add(new Button("Merge folders",this::merge));bottom.add(new Button("Providers",this::configure));left.add(bottom,"South");add(left,"West");
  JPanel right=new JPanel(new BorderLayout());right.setBackground(paper);add(right);
  JPanel top=new JPanel(new BorderLayout());top.setBackground(Color.WHITE);pad(top,6,12);
  tools.setOpaque(false);
  for(String s:List.of("Move","Pen","Erase","Link"))tools.add(new Button(s,()->mode(s)));
  tools.add(new Button("+ Note",()->edit(null,true)));tools.add(new Button("+ Agent",()->edit(null,false)));
  tools.add(new Button("Undo",this::back));tools.add(new Button("Delete",this::removeCard));
  top.add(tools);
  Button run=new Button("Run chain",this::runChain);run.on(true);top.add(run,"East");
  right.add(top,"North");right.add(surface);
  JPanel foot=new JPanel(new BorderLayout());foot.setBackground(Color.WHITE);pad(foot,4,14);
  heading.setFont(font(14,true));status.setForeground(muted);status.setHorizontalAlignment(0);foot.add(heading,"West");foot.add(status);
  JPanel view=new JPanel();view.setOpaque(false);zoom.setPreferredSize(new Dimension(48,24));view.add(zoom);view.add(new Button("Fit",this::fit));view.add(new Button("Stop",this::stop));foot.add(view,"East");right.add(foot,"South");
  sidebar();mode("Move");key("control Z",this::back);key("DELETE",this::removeCard);key("ESCAPE",this::reset);
 }
 void key(String k,Runnable r){getInputMap(WHEN_IN_FOCUSED_WINDOW).put(KeyStroke.getKeyStroke(k),k);getActionMap().put(k,new AbstractAction(){public void actionPerformed(ActionEvent e){r.run();}});}
 void removeCard(){if(selected==null||busy)return;mark();page.cards.remove(selected);for(Card c:page.cards)c.to.remove(selected.id);reset();save();}
 void fit(){
  Rectangle2D r=null;
  for(Card c:page.cards){var b=new Rectangle2D.Double(c.x,c.y,258,c.h());r=r==null?b:r.createUnion(b);}
  for(var s:page.strokes)r=r==null?s.getBounds2D():r.createUnion(s.getBounds2D());
  if(r==null)r=new Rectangle(0,0,1,1);
  page.z=Math.max(.05,Math.min(1.25,Math.min(surface.getWidth()/(r.getWidth()+100),surface.getHeight()/(r.getHeight()+100))));
  page.dx=surface.getWidth()/2.-r.getCenterX()*page.z;page.dy=surface.getHeight()/2.-r.getCenterY()*page.z;surface.repaint();save();
 }
 class Surface extends JPanel {
  double px,py,mx,my;Card drag;Path2D.Double path;boolean pan;float lift;
  javax.swing.Timer anim=new javax.swing.Timer(16,e->{lift+=((drag==null?0:1)-lift)*.35f;if(lift<.01||lift>.99)((javax.swing.Timer)e.getSource()).stop();repaint();});
  double x(int x){return (x-page.dx)/page.z;}
  double y(int y){return (y-page.dy)/page.z;}
  Card hit(double x,double y){for(int i=page.cards.size()-1;i>=0;i--){Card c=page.cards.get(i);if(c.hit(x,y))return c;}return null;}
  Surface(){
   setBackground(paper);
   MouseAdapter m=new MouseAdapter(){
    public void mouseMoved(MouseEvent e){
     mx=x(e.getX());my=y(e.getY());hover=hit(mx,my);
     setCursor(Cursor.getPredefinedCursor((tool.equals("Pen")||tool.equals("Erase"))?1:hover!=null?12:tool.equals("Move")?13:1));repaint();
    }
    public void mousePressed(MouseEvent e){
     requestFocusInWindow();px=e.getX();py=e.getY();mouseMoved(e);
     if(!SwingUtilities.isLeftMouseButton(e)||busy){pan=true;return;}
     if(tool.equals("Erase")){mark();erase();}else if(tool.equals("Pen")){
      mark();path=new Path2D.Double();path.moveTo(mx,my);path.lineTo(mx+.01,my);page.strokes.add(path);
     }else if(tool.equals("Link")){
      if(source!=null&&hover!=null&&hover!=source){
       mark();if(!source.to.add(hover.id))source.to.remove(hover.id);source=null;save();
      }else source=hover;
     }else{
      selected=hover;
      if(selected==null)pan=true;
      else if(e.getClickCount()==2)edit(selected,selected.note());
      else{drag=selected;anim.start();}
     }repaint();
    }
    public void mouseDragged(MouseEvent e){
     double a=e.getX()-px,b=e.getY()-py;
     if(pan){page.dx+=a;page.dy+=b;}
     else if(tool.equals("Erase")){mouseMoved(e);erase();}else if(path!=null){
      double u=x(e.getX()),v=y(e.getY());path.quadTo(mx,my,(mx+u)/2,(my+v)/2);mx=u;my=v;
     }else if(drag!=null){if(!moved){mark();moved=true;}drag.x+=a/page.z;drag.y+=b/page.z;}
     px=e.getX();py=e.getY();repaint();
    }
    void erase(){
     var pen=new BasicStroke((float)(12/page.z),1,1);
     if(page.strokes.removeIf(p->pen.createStrokedShape(p).contains(mx,my)))moved=true;
    }
    boolean moved;
    public void mouseReleased(MouseEvent e){
     if(path!=null)path.lineTo(mx,my);
     if(path!=null||moved||pan)save();path=null;drag=null;pan=moved=false;anim.restart();repaint();
    }
    public void mouseWheelMoved(MouseWheelEvent e){
     double a=x(e.getX()),b=y(e.getY());page.z=Math.max(.05,Math.min(4,page.z*Math.pow(1.12,-e.getPreciseWheelRotation())));
     page.dx=e.getX()-a*page.z;page.dy=e.getY()-b*page.z;repaint();later.restart();
    }
   };addMouseListener(m);addMouseMotionListener(m);addMouseWheelListener(m);later.setRepeats(false);
  }
  javax.swing.Timer later=new javax.swing.Timer(400,e->save());
  protected void paintComponent(Graphics gr){
   super.paintComponent(gr);Graphics2D g=(Graphics2D)gr.create();smooth(g);
   zoom.setText(Math.round(page.z*100)+"%");
   double gap=24*page.z;while(gap<15)gap*=2;
   g.setColor(new Color(0xd6dcd9));
   for(double i=page.dx%gap;i<getWidth();i+=gap)for(double j=page.dy%gap;j<getHeight();j+=gap)g.fill(new Ellipse2D.Double(i,j,1.65,1.65));
   g.translate(page.dx,page.dy);g.scale(page.z,page.z);
   g.setColor(ink);g.setStroke(new BasicStroke(2.7f,1,1));for(var p:page.strokes)g.draw(p);
   g.setStroke(new BasicStroke(2,1,1));
   for(Card c:page.cards)for(Card t:page.cards)if(c.to.contains(t.id))arrow(g,c,t);
   if(source!=null){g.setColor(teal);g.draw(new Line2D.Double(source.x+129,source.y+70,mx,my));}
   for(Card c:page.cards)if(c!=drag)draw(g,c);if(drag!=null)draw(g,drag);g.dispose();
  }
  void arrow(Graphics2D g,Card a,Card b){
   double x=a.x+129,y=a.y+a.h()/2.,u=b.x+129,v=b.y+b.h()/2.;
   double dx=u-x,dy=v-y;
   if(dx==0&&dy==0)return;
   double t=1/Math.max(Math.abs(dx)/129,Math.abs(dy)*2/a.h()),s=1/Math.max(Math.abs(dx)/129,Math.abs(dy)*2/b.h());
   x+=dx*t;y+=dy*t;u-=dx*s;v-=dy*s;
   g.setColor(teal);g.draw(new Line2D.Double(x,y,u,v));g.fill(new Ellipse2D.Double(x-4,y-4,8,8));
   var old=g.getTransform();g.translate(u,v);g.rotate(Math.atan2(dy,dx));g.fillPolygon(new int[]{0,-12,-12},new int[]{0,-6,6},3);g.setTransform(old);
  }
  void draw(Graphics2D orig,Card c){
   Graphics2D g=(Graphics2D)orig.create();g.translate(c.x,c.y);int h=c.h();
   if(c==selected)g.translate(0,-4*lift);
   for(int i=1;i<=6;i++){g.setColor(new Color(20,40,38,5));g.fillRoundRect(-i,4-i,258+2*i,h+2*i,22,22);}
   g.setColor(c.note()?new Color(0xffefbb):Color.WHITE);g.fillRoundRect(0,0,258,h,18,18);
   boolean focus=c==selected||c==source||c==running;
   g.setStroke(new BasicStroke(focus?2.4f:1.2f));g.setColor(focus?teal:c==hover?new Color(0x71ada4):new Color(0,0,0,25));g.drawRoundRect(0,0,258,h,18,18);
   g.clipRect(15,4,228,h-8);
   g.setColor(c.note()?new Color(0x855910):teal);g.setFont(font(11,true));
   g.drawString(c.note()?"NOTE":c.provider.toUpperCase(Locale.ROOT),18,25);
   if(!c.note()){g.setColor(c==running?teal:muted);g.drawString(c==running?"Running":c.out.isEmpty()?"Ready":c.out.startsWith("Error:")?"Failed":"Result",191,25);}
   g.setColor(ink);g.setFont(font(19,true));g.drawString(c.role,18,53);
   lines(g,c.task,80,c.note()?4:2);
   if(!c.note()){
    g.setColor(new Color(0xf0f5f3));g.fillRoundRect(15,112,228,80,12,12);g.setColor(muted);
    lines(g,c.out.isEmpty()?"Output will appear here":c.out,134,3);
   }g.dispose();
  }
  void lines(Graphics2D g,String s,int y,int count){
   g.setFont(font(14,false));var fm=g.getFontMetrics();
   for(String line:s.split("\n",-1)){
    do{
     int n=Math.min(36,line.length());while(n>1&&fm.stringWidth(line.substring(0,n))>206)n--;
     if(n<line.length()&&line.lastIndexOf(' ',n)>0)n=line.lastIndexOf(' ',n);
     g.drawString(line.substring(0,n),23,y);line=line.substring(n).stripLeading();y+=19;if(--count==0)return;
    }while(!line.isEmpty());
   }
  }
 }
 static JTextArea area(String s,int rows){var a=new JTextArea(s,rows,38);a.setLineWrap(true);a.setWrapStyleWord(true);a.setFont(font(14,false));pad(a,6,6);return a;}
 void edit(Card c,boolean note){
  if(busy)return;
  var name=new JTextField(c==null?(note?"Idea":"Researcher"):c.role);
  var task=area(c==null?"":c.task,5);
  var provider=new JComboBox<>(commands.keySet().toArray(String[]::new));
  if(c!=null)provider.setSelectedItem(c.provider);
  var out=area(c==null?"":c.out,8);out.setEditable(false);
  var fields=new ArrayList<Object>();Collections.addAll(fields,note?"Title":"Role",name);
  if(!note)Collections.addAll(fields,"Provider",provider);
  Collections.addAll(fields,note?"Note":"Instructions",new JScrollPane(task));
  if(!note&&c!=null)Collections.addAll(fields,"Last output",new JScrollPane(out));
  if(JOptionPane.showConfirmDialog(this,fields.toArray(),note?"Note":"Agent",2,-1)!=0||name.getText().isBlank())return;
  mark();
  if(c==null){
   double x=surface.x(surface.getWidth()/2)-129,y=surface.y(surface.getHeight()/2)-88;
   while(surface.hit(x+129,y+80)!=null){x+=32;y+=32;}
   c=new Card("","","",x,y);page.cards.add(c);
  }
  String p=note?"":String.valueOf(provider.getSelectedItem());
  if(!task.getText().equals(c.task)||!name.getText().equals(c.role)||!p.equals(c.provider))c.out="";
  c.role=name.getText();c.task=task.getText();c.provider=p;mode("Move");selected=c;save();surface.repaint();
 }
 void providers(){
  commands.put("Offline echo",List.of());
  String user=System.getProperty("user.home");
  commands.put("Codex",List.of("node",user+"/AppData/Roaming/npm/node_modules/@openai/codex/bin/codex.js","exec","--ephemeral","--skip-git-repo-check","--sandbox","read-only","-"));
  commands.put("Claude",List.of(user+"/.local/bin/claude.exe","-p","--tools","","--no-session-persistence"));
  try{
   if(Files.isDirectory(home))try(var stream=Files.list(home)){
    for(Path p:stream.filter(p->p.toString().endsWith(".provider")).sorted().toList()){
     var args=Files.readAllLines(p);if(!args.isEmpty())commands.put("Local · "+p.getFileName().toString().replace(".provider",""),args);
    }
   }
  }catch(Exception e){info(e.toString());}
 }
 void configure(){
  if(busy)return;
  var name=new JTextField();var args=area("",5);
  if(JOptionPane.showConfirmDialog(this,new Object[]{"Available: "+String.join(", ",commands.keySet()),"New provider name",name,"Trusted executable path, then one argument per line",new JScrollPane(args),"Reads stdin and returns text on stdout. Runs with your permissions."},"Add a local program",2,-1)!=0)return;
  try{
   String n=name.getText().strip();if(!n.matches("[A-Za-z0-9 _-]{1,32}")||!Files.isRegularFile(Path.of(args.getText().lines().findFirst().orElse(""))))throw new IOException("Use a short name and an existing executable path.");
   Files.writeString(home.resolve(n+".provider"),args.getText(),StandardOpenOption.CREATE_NEW);providers();info("Added "+n);
  }catch(Exception e){JOptionPane.showMessageDialog(this,e.getMessage());}
 }
 static List<Card> order(Page p,Card start){
  Set<Card> pending=new LinkedHashSet<>();pending.add(start);
  boolean changed;
  do{changed=false;for(Card c:p.cards)if(!pending.contains(c)&&pending.stream().anyMatch(a->a.to.contains(c.id))){pending.add(c);changed=true;}}while(changed);
  List<Card> result=new ArrayList<>();
  while(!pending.isEmpty()){
   Card c=pending.stream().filter(t->pending.stream().noneMatch(a->a.to.contains(t.id))).findFirst().orElseThrow(()->new IllegalArgumentException("Loop found. Unlink one arrow before running."));
   pending.remove(c);result.add(c);
  }return result;
 }
 static String prompt(Page p,Card c){
  StringBuilder s=new StringBuilder("Role: "+c.role+"\nTask: "+c.task+"\n");
  for(Card a:p.cards)if(a.to.contains(c.id))s.append("\nInput from ").append(a.role).append(":\n").append(a.note()?a.task:a.out).append("\n");
  return s.toString();
 }
 void stop(){
  if(!busy)return;cancelled=true;Process p=process;
  if(p!=null){p.descendants().forEach(ProcessHandle::destroyForcibly);p.destroyForcibly();}
 }
 String execute(Card c,String input)throws Exception{
  var args=commands.get(c.provider);if(args==null)throw new IOException("Unknown provider");
  if(args.isEmpty()){Thread.sleep(450);return input;}
  Path dir=Files.createDirectories(home.resolve("sessions").resolve(page.id).resolve(c.id));
  Path err=Files.createTempFile(dir,"run",".log");
  try{
   Process p=new ProcessBuilder(args).directory(dir.toFile()).redirectError(err.toFile()).start();process=p;
   if(cancelled){stop();throw new IOException("Stopped");}
   try(var stdin=p.getOutputStream()){stdin.write(input.getBytes(UTF_8));}
   StringBuilder result=new StringBuilder();char[] buf=new char[1024];
   try(Reader r=new InputStreamReader(p.getInputStream(),UTF_8)){
    for(int n;(n=r.read(buf))!=-1;){
     result.append(buf,0,n);if(result.length()>200000)throw new IOException("Exceeded 200k characters");
     String chunk=result.toString();SwingUtilities.invokeLater(()->{if(running==c){c.out=chunk;surface.repaint();}});
    }
   }
   if(p.waitFor()!=0||result.toString().isBlank()){
    try(var log=Files.newInputStream(err)){throw new IOException("Exit "+p.exitValue()+"  "+new String(log.readNBytes(1200),UTF_8));}
   }
   return result.toString().strip();
  }finally{if(process!=null&&process.isAlive())process.destroyForcibly();process=null;Files.deleteIfExists(err);}
 }
 void runChain(){
  if(busy)return;
  if(selected==null){info("Select a starting note or agent first");return;}
  List<Card> route;
  try{route=order(page,selected);}catch(Exception e){info(e.getMessage());return;}
  var agents=route.stream().filter(c->!c.note()).toList();
  if(agents.isEmpty()){info("Connect a note to an agent first");return;}
  StringBuilder summary=new StringBuilder();
  for(Card c:agents){
   summary.append(c.role+"  /  "+c.provider+"\n");
   for(Card a:page.cards)if(a.to.contains(c.id))summary.append("    from "+a.role+(a.note()?" (note)":route.contains(a)?" (new output)":" (saved output)")+"\n");
  }
  var review=area(summary.toString(),9);review.setEditable(false);
  if(JOptionPane.showConfirmDialog(this,new Object[]{new JScrollPane(review),"Each agent receives its role, instructions and direct inputs.","Offline echo stays local. Other programs may send data and use credits.","Only run providers you trust. Replace previous results?"},"Run chain",0,-1)!=0)return;
  mark();busy=true;cancelled=false;
  new SwingWorker<Void,Void>(){
   String message="Chain complete";
   protected Void doInBackground()throws Exception{
    for(Card c:agents){
     if(cancelled)break;
     String input=prompt(page,c);
     SwingUtilities.invokeAndWait(()->{running=c;info("Running "+c.role);surface.repaint();});
     try{
      String result=Board.this.execute(c,input);
      SwingUtilities.invokeAndWait(()->{if(!cancelled)c.out=result;save();surface.repaint();});
     }catch(Exception e){
      message="Run failed. Double-click the card for details.";
      SwingUtilities.invokeAndWait(()->c.out="Error: "+(cancelled?"Stopped":e.getMessage()));break;
     }
    }return null;
   }
   protected void done(){
    try{get();}catch(Exception e){message=e.toString();}
    busy=false;running=null;save();if(!status.getText().startsWith("SAVE FAILED"))info(cancelled?"Stopped":message);surface.repaint();
   }
  }.execute();
 }
 static void check(boolean ok){if(!ok)throw new AssertionError();}
 static void test()throws Exception{
  Book b=new Book();Page p=b.pages.get(0);Card a=p.cards.get(0),c=p.cards.get(1),d=p.cards.get(2);
  check(order(p,a).equals(p.cards));check(prompt(p,c).contains(a.task));check(!prompt(p,d).contains(a.task));
  d.to.add(c.id);try{order(p,a);throw new AssertionError();}catch(IllegalArgumentException expected){}d.to.clear();
  Page other=new Page("Work",p.name);b.pages.add(other);b.merge("Work","Studio");check(!other.name.equals(p.name)&&b.pages.size()==2);
  Path2D.Double line=new Path2D.Double();line.moveTo(1,2);line.lineTo(20,40);p.strokes.add(line);
  check(((Book)decode(bytes(b))).pages.get(0).strokes.size()==1);p.strokes.clear();
  Board app=new Board(b);home=Files.createTempDirectory(Path.of("build"),"qa");file=home.resolve("boards.bin");
  app.save();check(((Book)decode(Files.readAllBytes(file))).pages.get(0).cards.get(0).to.contains(c.id));
  c.out=app.execute(c,prompt(p,c));check(app.execute(d,prompt(p,d)).contains(a.task));c.out="";
  app.commands.put("Process test",List.of(Path.of(System.getProperty("java.home"),"bin","java.exe").toString(),"-cp",Path.of("build/classes").toAbsolutePath().toString(),"Board","--echo"));
  Card probe=new Card("probe","","Process test",0,0);check(app.execute(probe,"Olá • test").equals("Olá • test"));
  JFrame f=new JFrame();f.setContentPane(app);f.setUndecorated(true);
  for(int w:new int[]{1160,940}){
   f.setSize(w,760);f.addNotify();f.validate();app.fit();f.validate();
   BufferedImage im=new BufferedImage(w,760,1);Graphics2D g=im.createGraphics();app.printAll(g);g.dispose();ImageIO.write(im,"png",new File("build/view"+w+".png"));
  }app.mode("Pen");
  for(int id:new int[]{501,506,502}){
   app.surface.dispatchEvent(new MouseEvent(app.surface,id,1,0,id==501?50:85,150,1,false,1));
  }
  check(p.strokes.size()==1);app.back();check(app.page.strokes.isEmpty());
  f.dispose();System.out.println("PASS storage, merge, links, cycle, offline chain, UTF-8 subprocess, layouts");
 }
 public static void main(String[] args)throws Exception{
  if(args.length>0&&args[0].equals("--echo")){System.out.write(System.in.readAllBytes());return;}
  UIManager.setLookAndFeel(UIManager.getSystemLookAndFeelClassName());
  if(args.length>0&&args[0].equals("--test")){
   SwingUtilities.invokeAndWait(()->{try{test();}catch(Throwable t){t.printStackTrace();System.exit(1);}});System.exit(0);
  }
  SwingUtilities.invokeLater(()->{
   try{
    String path=System.getProperty("jpackage.app-path");
    if(path!=null)home=Path.of(path).getParent().getParent().getParent().getParent().resolve("data");
    if(args.length>0&&args[0].equals("--smoke")){
     Board probe=new Board(new Book());
     Files.writeString(home.getParent().resolve("build/smoke.txt"),home.toString());
     System.exit(0);
    }
    Files.createDirectories(home);file=home.resolve("boards.bin");
    lock=java.nio.channels.FileChannel.open(home.resolve("lock"),StandardOpenOption.CREATE,StandardOpenOption.WRITE);
    if(lock.tryLock()==null)throw new IOException("Folio is already open.");
    boolean fresh=!Files.exists(file);
    Board app=new Board(fresh?new Book():(Book)decode(Files.readAllBytes(file)));
    JFrame frame=new JFrame("Folio  /  Personal workspace");frame.setIconImage(logo());frame.setContentPane(app);frame.setMinimumSize(new Dimension(940,600));frame.setSize(1220,820);frame.setLocationRelativeTo(null);
    frame.addWindowListener(new WindowAdapter(){public void windowClosing(WindowEvent e){
     if(app.busy){app.stop();return;}app.save();if(!app.status.getText().startsWith("SAVE FAILED"))System.exit(0);
    }});frame.setDefaultCloseOperation(0);frame.setVisible(true);if(fresh)app.fit();
   }catch(Throwable e){JOptionPane.showMessageDialog(null,e.toString(),"Folio could not open",0);System.exit(1);}
  });
 }
}
