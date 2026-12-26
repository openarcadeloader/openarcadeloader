// Isolated FaceFit review patch. No normal rebuild paths or TSV settings change.
// Compile with the other MonsterEye sources and -main:FaceFitTestMain.
// Args: <.../review-facefit-game> <tool directory> <export directory>.
// The export directory contains head.tsv, eyes.tsv, hair.tsv and face-atlas.png;
// ../texture/hair.png supplies the hair image. Assets remain in the local kit.
using System;using System.IO;using System.Linq;using System.Collections.Generic;using System.Drawing;
public static partial class MonsterEyeRebuild {
 sealed class ImportedTestMesh {
  public List<double[]> V=new List<double[]>(),N=new List<double[]>();public List<float[]> UV=new List<float[]>();public List<int> Tags=new List<int>(),T=new List<int>();
  public void Add(string path){using(var r=new StreamReader(path)){var c=r.ReadLine().Split('\t');int nv=int.Parse(c[0]),nt=int.Parse(c[1]),off=V.Count;for(int i=0;i<nv;i++){var a=r.ReadLine().Split('\t').Select(Num).ToArray();if(a.Length!=9||a.Any(x=>double.IsNaN(x)||double.IsInfinity(x)))throw new Exception("invalid imported vertex");V.Add(a.Take(3).ToArray());N.Add(Norm(a.Skip(3).Take(3).ToArray()));UV.Add(a.Skip(6).Take(2).Select(x=>(float)x).ToArray());Tags.Add((int)a[8]);}for(int i=0;i<nt;i++){var t=r.ReadLine().Split('\t').Select(int.Parse).ToArray();if(t.Length!=3||t.Any(x=>x<0||x>=nv))throw new Exception("invalid imported triangle");T.AddRange(t.Select(x=>x+off));}}if(V.Count>65535)throw new Exception("Unity vertex limit");}
 }
 static double[] ImportedSurface(ImportedTestMesh m,double x,double y){
  double z=double.NegativeInfinity;
  for(int i=0;i<m.T.Count;i+=3){var a=m.V[m.T[i]];var b=m.V[m.T[i+1]];var c=m.V[m.T[i+2]];double den=(b[1]-c[1])*(a[0]-c[0])+(c[0]-b[0])*(a[1]-c[1]);if(Math.Abs(den)<1e-10)continue;double u=((b[1]-c[1])*(x-c[0])+(c[0]-b[0])*(y-c[1]))/den,v=((c[1]-a[1])*(x-c[0])+(a[0]-c[0])*(y-c[1]))/den;if(u<0||v<0||u+v>1)continue;z=Math.Max(z,u*a[2]+v*b[2]+(1-u-v)*c[2]);}
  if(double.IsNegativeInfinity(z))return m.V.OrderBy(p=>(p[0]-x)*(p[0]-x)+(p[1]-y)*(p[1]-y)).First();return new[]{x,y,z};
 }
 static byte[] ImportedFaceForTest(string export,string folder){
  var m=new ImportedTestMesh();m.Add(Path.Combine(export,"head.tsv"));int headCount=m.V.Count;var f=Face.Get(folder,"Jack");var r=f.Rig;int root=r.Names.IndexOf("JackFace:faceRoot");if(root<0)throw new Exception("no face root");
  var markers=f.SkinMarkers.Where(n=>r.Names.Contains("JackFace:"+n)).ToArray();var sites=new Dictionary<string,double[]>();
  const double mouth=-1.14743,half=.358;
  foreach(string n in markers){var p=(double[])f.L[n].Clone();int k;if(n.StartsWith("FMarker")&&int.TryParse(n.Substring(7),out k)&&k>=32&&k<=43){p[0]*=half/.45034;double t=Math.Min(1,Math.Abs(p[0])/half);p[1]=mouth+(k<=38?.016:-.016)*(1-t*t);}sites[n]=ImportedSurface(m,p[0],p[1]);}
  m.Add(Path.Combine(export,"eyes.tsv"));var bi=new List<int[]>();var bw=new List<float[]>();int jaw=r.Names.IndexOf("JackFace:jaw");
  for(int i=0;i<m.V.Count;i++){
   var p=m.V[i];var ws=new List<KeyValuePair<int,double>>();
   if(i>=headCount){string eye=p[0]<0?"RtEye":"LfEye";ws.Add(new KeyValuePair<int,double>(r.Names.IndexOf("JackFace:"+eye),1));}
   else {
    bool near=Math.Abs(p[0])<half*1.5&&Math.Abs(p[1]-mouth)<.35&&p[2]>0;bool lower=p[1]<mouth;
    if(p[2]>-.15)foreach(string n in markers){if(near&&f.OnJaw(n)!=lower)continue;double d=Len(Sub(p,sites[n]))/.23;double w=Math.Exp(-d*d);if(w>.005)ws.Add(new KeyValuePair<int,double>(r.Names.IndexOf("JackFace:"+n),w));}
    if(p[1]<mouth-.12&&p[2]>-.1&&jaw>=0)ws.Add(new KeyValuePair<int,double>(jaw,.12));
    ws.Add(new KeyValuePair<int,double>(root,.08));
   }
   int[] b;float[] wts;SkinOf(ws,out b,out wts);if(b.Any(x=>x<0||x>=r.Bones.Count)||Math.Abs(wts.Sum()-1)>1e-5)throw new Exception("invalid skin");bi.Add(b);bw.Add(wts);
   // The existing 1024px face cell, leaving the body and original arm atlas intact.
   m.UV[i]=new[]{.5f+.125f*m.UV[i][0],.25f*m.UV[i][1]};
  }
  return ImportedSkinBytes(folder,"JackFace",f,r,m,bi,bw);
 }
 static byte[] ImportedSkinBytes(string folder,string name,Face f,Rig rig,ImportedTestMesh m,List<int[]> bi,List<float[]> bw){
  var w=m.V.Select(f.ToWorld).ToList();var n=m.N.Select(p=>Norm(f.DirToWorld(p))).ToList();var t=m.T.ToList();
  // The game's anatomical frame is reflected. Check winding against transformed normals.
  for(int i=0;i<t.Count;i+=3){var cross=Cross(Sub(w[t[i+1]],w[t[i]]),Sub(w[t[i+2]],w[t[i]]));if(Dot(cross,Add(Add(n[t[i]],n[t[i+1]]),n[t[i+2]]))<0){int k=t[i+1];t[i+1]=t[i+2];t[i+2]=k;}}
  return SkinnedMeshBytes(folder,name,rig.Bones,rig.Bones.Select(rig.World).ToList(),rig.World(rig.Renderer),w,n,m.UV,bi,bw,t,"FaceFit isolated test",f.E/.052);
 }
 static byte[] ImportedHairForTest(string export,string folder){
  var m=new ImportedTestMesh();m.Add(Path.Combine(export,"hair.tsv"));var f=Face.Get(folder,"Jack");var r=Rig.Read(folder,"level20","Jack_hair",146);int head=r.Names.FindIndex(n=>n.EndsWith(" Head",StringComparison.OrdinalIgnoreCase)||n.EndsWith(":head",StringComparison.OrdinalIgnoreCase));if(head<0&&r.Bones.Count==1)head=0;if(head<0)throw new Exception("hair head bone missing");return ImportedSkinBytes(folder,"Jack_hair",f,r,m,m.V.Select(p=>new[]{head,0,0,0}).ToList(),m.V.Select(p=>new[]{1f,0,0,0}).ToList());
 }
 static byte[] LoadBottomPixels(string path,out int w,out int h){using(var b=new Bitmap(path)){w=b.Width;h=b.Height;var p=Pixels(b);var flip=new byte[p.Length];for(int y=0;y<h;y++)Buffer.BlockCopy(p,y*w*4,flip,(h-1-y)*w*4,w*4);return flip;}}
 public static int PatchFaceFitTest(string[] a){
  string game=Path.GetFullPath(a[0]),export=Path.GetFullPath(a[2]);if(!game.EndsWith("/review-facefit-game"))throw new Exception("isolated review game required");ToolDir=a[1];DataDir=Path.Combine(game,"MonsterEye_Data");string path=Path.Combine(DataDir,"sharedassets2.assets");var asset=SerializedFile.Read(path);
  byte[] face=ImportedFaceForTest(export,DataDir),hair=ImportedHairForTest(export,DataDir);
  foreach(var pair in new[]{Tuple.Create(156L,face),Tuple.Create(146L,hair)}){var old=SkinMesh.Read(asset.Objects.Single(o=>o.PathId==pair.Item1).Data);var now=SkinMesh.Read(pair.Item2);if(old.Bind.Count!=now.Bind.Count||old.Bind.Zip(now.Bind,(x,y)=>x.Zip(y,(p,q)=>Math.Abs(p-q)).Max()).Max()>1e-6)throw new Exception("bind pose changed: "+pair.Item1);if(now.V.Any(v=>v.Any(x=>double.IsNaN(x)||double.IsInfinity(x)))||now.Weight.Any(w=>Math.Abs(w.Sum()-1)>1e-5))throw new Exception("invalid mesh");asset.Objects.Single(o=>o.PathId==pair.Item1).Data=pair.Item2;Console.WriteLine("validated bones/binds/finite/weights "+pair.Item1);}
  int tw,th;var px=DecodeTexture(DataDir,"sharedassets2.assets",64,out tw,out th);int fw,fh;var fp=LoadBottomPixels(Path.Combine(export,"face-atlas.png"),out fw,out fh);if(fw!=1024||fh!=1024||tw!=8192||th!=4096)throw new Exception("unexpected atlas size");for(int y=0;y<fh;y++)Buffer.BlockCopy(fp,y*fw*4,px,(y*tw+4096)*4,fw*4);asset.Objects.Single(o=>o.PathId==64).Data=MipTexture("Jack_Diffuse",tw,th,px,1,false);
  int hw,hh;var hp=LoadBottomPixels(Path.Combine(export,"../texture/hair.png"),out hw,out hh);asset.Objects.Single(o=>o.PathId==105).Data=MipTexture("Jack_hair",hw,hh,hp,0,true);
  File.WriteAllBytes(path,asset.Write());Console.WriteLine("FaceFit test patched only 64,105,146,156");return 0;
 }
}
public class FaceFitTestMain
{
    public static int Main(string[] args)
    {
        if (args.Length != 3)
        {
            Console.Error.WriteLine("usage: FaceFitTest <.../review-facefit-game> <tool directory> <export directory>");
            return 2;
        }
        return MonsterEyeRebuild.PatchFaceFitTest(args);
    }
}
