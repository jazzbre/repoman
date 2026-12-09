using System;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using System.Drawing;
using System.Collections.Specialized;
using System.Runtime.InteropServices.ComTypes;

[ComVisible(true), Guid("00000121-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IDropSource {
    [PreserveSig] int QueryContinueDrag([MarshalAs(UnmanagedType.Bool)] bool escape, uint keys);
    [PreserveSig] int GiveFeedback(uint effect);
}
[ComVisible(true), Guid("DE5BF786-477A-11D2-839D-00C04FD918D0"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IDropSourceNotify {
    [PreserveSig] int DragEnterTarget(IntPtr window);
    [PreserveSig] int DragLeaveTarget();
}
[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public class DropSource : IDropSource, IDropSourceNotify {
    public IntPtr target;
    public int feedbackCount;
    public uint lastEffect;
    public IntPtr entered;
    public int DragEnterTarget(IntPtr window) { entered=window;Console.Error.WriteLine("enter "+window+" expected "+target); return 0; }
    public int DragLeaveTarget() { entered=IntPtr.Zero;return 0; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    public bool OverTarget() {Point point; return GetCursorPos(out point) && WindowFromPoint(point) == target;}
    public int QueryContinueDrag(bool escape, uint keys) {
        if (escape || !OverTarget() || entered!=IntPtr.Zero && entered!=target) {return 0x40101;}
        if (feedbackCount>12) {return 0x40101;}
        return feedbackCount > 1 && lastEffect != 0 ? 0x40100 : 0;
    }
    public int GiveFeedback(uint effect) { feedbackCount++;lastEffect=effect;return 0x40102;}
}
class Driver {
    [ComImport, Guid("b63ea76d-1f85-456f-a19c-48159efa858b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellItemArray {
        void BindToHandler(IntPtr context, ref Guid bhid, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out System.Runtime.InteropServices.ComTypes.IDataObject result);
    }
    [DllImport("shell32.dll",CharSet=CharSet.Unicode,PreserveSig=false)] static extern void SHParseDisplayName(string name,IntPtr context,out IntPtr pidl,uint flags,IntPtr attributes);
    [DllImport("shell32.dll",PreserveSig=false)] static extern void SHCreateShellItemArrayFromIDLists(uint count,IntPtr[] pidls,out IShellItemArray items);
    [DllImport("ole32.dll")] static extern int DoDragDrop([MarshalAs(UnmanagedType.Interface)] System.Runtime.InteropServices.ComTypes.IDataObject data, IDropSource source, uint allowed, out uint effect);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool PostThreadMessage(uint thread, uint message, UIntPtr param, IntPtr extra);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    [STAThread] static int Main(string[] paths) {
        SetProcessDPIAware();
        Application.OleRequired();
        var source = new DropSource { target = new IntPtr(long.Parse(paths[0])) };
        if (!source.OverTarget()) {Console.Error.WriteLine("Pointer outside test target"); return 3;}
        var files = new StringCollection();
        for (int i=1;i<paths.Length;i++) {files.Add(paths[i]);}
        IntPtr[] pidls = new IntPtr[files.Count];
        for(int i=0;i<files.Count;i++) SHParseDisplayName(files[i], IntPtr.Zero, out pidls[i], 0, IntPtr.Zero);
        IShellItemArray items; SHCreateShellItemArrayFromIDLists((uint)pidls.Length,pidls,out items);
        Guid bhid=new Guid("B8C0BD9F-ED24-455C-83E6-D5390C4FE8C4"),iid=new Guid("0000010e-0000-0000-C000-000000000046");
        System.Runtime.InteropServices.ComTypes.IDataObject data;items.BindToHandler(IntPtr.Zero,ref bhid,ref iid,out data);
        foreach(IntPtr pidl in pidls) Marshal.FreeCoTaskMem(pidl);
        var thread = GetCurrentThreadId();
        Point location;GetCursorPos(out location);
        var position = new IntPtr((location.Y << 16) | (location.X & 0xFFFF));
        uint effect;
        using (var tick = new System.Threading.Timer(_ => { PostThreadMessage(thread,0x0200,new UIntPtr(1),position);PostThreadMessage(thread,0x0202,UIntPtr.Zero,position); },null,80,80)) {
            int result = DoDragDrop(data,source,1,out effect);
            Console.WriteLine("Drop result {0:X} effect {1} feedback {2} last {3}",result,effect,source.feedbackCount,source.lastEffect);
            return result == 0x40100 && effect != 0 ? 0 : 4;
        }
    }
}
