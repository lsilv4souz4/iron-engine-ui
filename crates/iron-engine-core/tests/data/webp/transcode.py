"""Rewrites the VP8 headers of a lossy WebP: loop filter type/level/sharpness
and the number of token partitions, keeping every coded decision. Used to
make fixtures for features libwebp's encoder (through Pillow) doesn't expose."""
import os, re, struct

def _tables():
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../src/image/webp/tables.rs")
    src = open(path, encoding="utf-8").read()
    def arr(name):
        j = src.index("=", src.index(name)); k = src.index(";", j)
        return [int(x) for x in re.findall(r"\d+", src[j:k])]
    return arr("KF_BMODE_PROBS"), arr("COEFF_UPDATE_PROBS"), arr("DEFAULT_COEFF_PROBS")

KF_BMODE, UPD, DEF = _tables()

class Dec:
    def __init__(s, d):
        s.d=d; s.p=2; s.v=(d[0]<<8)|d[1] if len(d)>1 else 0; s.r=255; s.c=0; s.log=[]
    def b(s, prob):
        split = 1 + (((s.r-1)*prob)>>8); S = split<<8
        if s.v >= S: bit=1; s.r-=split; s.v-=S
        else: bit=0; s.r=split
        while s.r < 128:
            s.v=(s.v<<1)&0xffff; s.r<<=1; s.c+=1
            if s.c==8:
                s.c=0; s.v |= s.d[s.p] if s.p < len(s.d) else 0; s.p+=1
        s.log.append((prob,bit)); return bit
    def lit(s,n):
        v=0
        for _ in range(n): v=(v<<1)|s.b(128)
        return v
    def sig(s,n):
        v=s.lit(n); return -v if s.b(128) else v

class Enc:
    def __init__(s): s.out=bytearray(); s.r=255; s.bot=0; s.bc=24
    def add1(s):
        i=len(s.out)-1
        while s.out[i]==255: s.out[i]=0; i-=1
        s.out[i]+=1
    def b(s, prob, bit):
        split = 1 + (((s.r-1)*prob)>>8)
        if bit: s.bot+=split; s.r-=split
        else: s.r=split
        while s.r < 128:
            s.r<<=1
            if s.bot & (1<<31): s.add1()
            s.bot=(s.bot<<1)&0xffffffff
            s.bc-=1
            if s.bc==0:
                s.out.append((s.bot>>24)&0xff); s.bot&=(1<<24)-1; s.bc=8
    def lit(s,v,n):
        for i in range(n-1,-1,-1): s.b(128,(v>>i)&1)
    def sig(s,v,n):
        s.lit(abs(v),n); s.b(128, 1 if v<0 else 0)
    def flush(s):
        c=s.bc; v=s.bot
        if v & (1<<(32-c)): s.add1()
        v=(v<<(c&7))&0xffffffff; c>>=3
        for _ in range(c): v=(v<<8)&0xffffffff
        for _ in range(4): s.out.append((v>>24)&0xff); v=(v<<8)&0xffffffff
        return bytes(s.out)

BANDS=[0,1,2,3,6,4,5,6,6,6,6,6,6,6,6,7,0]
CAT=[[173,148,140],[176,155,140,135],[180,157,141,134,130],[254,254,243,230,196,177,153,140,133,130,129]]
TREE=[0,2,-1,4,-2,6,8,12,-3,10,-5,-6,-4,14,-7,16,-8,-9]

def transcode(vp8, simple=None, level=None, sharp=None, log2parts=None):
    tag=vp8[0]|(vp8[1]<<8)|(vp8[2]<<16); p1=tag>>5
    first=vp8[10:10+p1]; rest=vp8[10+p1:]
    d=Dec(first)
    H={}
    H['cs']=d.b(128); H['clamp']=d.b(128)
    H['seg']=d.b(128); segprobs=[255]*3; upd_map=0
    seg_ops=[]  # raw header sub-log for segments
    st=len(d.log)
    if H['seg']:
        upd_map=d.b(128)
        if d.b(128):
            d.b(128)
            for _ in range(4):
                if d.b(128): d.sig(7)
            for _ in range(4):
                if d.b(128): d.sig(6)
        if upd_map:
            for i in range(3):
                if d.b(128): segprobs[i]=d.lit(8)
    seg_log=d.log[st:]
    H['simple']=d.b(128); H['level']=d.lit(6); H['sharp']=d.lit(3)
    st=len(d.log)
    lfd=d.b(128)
    if lfd and d.b(128):
        for _ in range(8):
            if d.b(128): d.sig(6)
    lf_log=d.log[st:]
    H['parts']=d.lit(2)
    st=len(d.log)
    d.lit(7)
    for _ in range(5):
        if d.b(128): d.sig(4)
    d.b(128)
    probs=list(DEF)
    for i in range(1056):
        if d.b(UPD[i]): probs[i]=d.lit(8)
    use_skip=d.b(128); skip_p=d.lit(8) if use_skip else 0
    rest_hdr_log=d.log[st:]
    w=(vp8[6]|(vp8[7]<<8))&0x3fff; h=(vp8[8]|(vp8[9]<<8))&0x3fff
    mbw=(w+15)//16; mbh=(h+15)//16
    # modes
    st=len(d.log)
    mbs=[]
    top=[0]*(mbw*4)
    for my in range(mbh):
        left=[0]*4; row=[]
        for mx in range(mbw):
            if upd_map:
                if not d.b(segprobs[0]): d.b(segprobs[1])
                else: d.b(segprobs[2])
            skip = d.b(skip_p) if use_skip else 0
            i4 = not d.b(145)
            if not i4:
                if d.b(156): m = 1 if d.b(128) else 3
                else: m = 2 if d.b(163) else 0
                for k in range(4): top[mx*4+k]=m; left[k]=m
            else:
                for y in range(4):
                    ym=left[y]
                    for x in range(4):
                        pr=KF_BMODE[(top[mx*4+x]*10+ym)*9:(top[mx*4+x]*10+ym)*9+9]
                        i=0
                        while True:
                            nx=TREE[i+d.b(pr[i>>1])]
                            if nx>0: i=nx
                            else: ym=-nx; break
                        top[mx*4+x]=ym
                    left[y]=ym
            if not d.b(142): pass
            elif not d.b(114): pass
            else: d.b(183)
            row.append((skip, i4))
        mbs.append(row)
    mode_log=d.log[st:]
    # token partitions (original)
    nparts=1<<H['parts']
    sizes=[]; off=3*(nparts-1)
    for i in range(nparts-1): sizes.append(rest[3*i]|(rest[3*i+1]<<8)|(rest[3*i+2]<<16))
    parts=[]; o=off
    for s_ in sizes: parts.append(rest[o:o+s_]); o+=s_
    parts.append(rest[o:])
    decs=[Dec(pp) for pp in parts]
    P=lambda t,b,c: probs[((t*8+b)*3+c)*11:((t*8+b)*3+c)*11+11]
    def coeffs(dd, t, ctx, first):
        n=first; p=P(t,BANDS[n],ctx)
        while n<16:
            if not dd.b(p[0]): return n
            while not dd.b(p[1]):
                n+=1
                if n==16: return 16
                p=P(t,BANDS[n],0)
            if not dd.b(p[2]): v=1; p=P(t,BANDS[n+1],1)
            else:
                if not dd.b(p[3]):
                    if dd.b(p[4]): dd.b(p[5])
                elif not dd.b(p[6]):
                    if not dd.b(p[7]): dd.b(159)
                    else: dd.b(165); dd.b(145)
                else:
                    b1=dd.b(p[8]); b0=dd.b(p[9+b1])
                    for pr in CAT[2*b1+b0]: dd.b(pr)
                p=P(t,BANDS[n+1],2)
            dd.b(128); n+=1
        return 16
    row_logs=[]
    ntop=[[0]*9 for _ in range(mbw)]  # 4 y,2 u,2 v,dc
    for my in range(mbh):
        dd=decs[my % nparts]; st=len(dd.log)
        nl=[0]*9
        for mx in range(mbw):
            skip,i4=mbs[my][mx]
            T=ntop[mx]
            if skip:
                for k in range(8): T[k]=0; nl[k]=0
                if not i4: T[8]=0; nl[8]=0
                continue
            first=0; t=3
            if not i4:
                nz=coeffs(dd,1,T[8]+nl[8],0); T[8]=nl[8]=int(nz>0); first=1; t=0
            for y in range(4):
                for x in range(4):
                    nz=coeffs(dd,t,T[x]+nl[y],first); f=int(nz>first); T[x]=f; nl[y]=f
            for ch in (4,6):
                for y in range(2):
                    for x in range(2):
                        nz=coeffs(dd,2,T[ch+x]+nl[ch+y],0); f=int(nz>0); T[ch+x]=f; nl[ch+y]=f
        row_logs.append(dd.log[st:])
    # re-encode
    if simple is not None: H['simple']=simple
    if level is not None: H['level']=level
    if sharp is not None: H['sharp']=sharp
    if log2parts is not None: H['parts']=log2parts
    e=Enc()
    e.b(128,H['cs']); e.b(128,H['clamp']); e.b(128,H['seg'])
    for pr,bt in seg_log: e.b(pr,bt)
    e.b(128,H['simple']); e.lit(H['level'],6); e.lit(H['sharp'],3)
    for pr,bt in lf_log: e.b(pr,bt)
    e.lit(H['parts'],2)
    for pr,bt in rest_hdr_log: e.b(pr,bt)
    for pr,bt in mode_log: e.b(pr,bt)
    first_out=e.flush()
    n=1<<H['parts']; encs=[Enc() for _ in range(n)]
    for my,lg in enumerate(row_logs):
        for pr,bt in lg: encs[my%n].b(pr,bt)
    pout=[x.flush() for x in encs]
    body=b''.join(struct.pack('<I',len(x))[:3] for x in pout[:-1])+b''.join(pout)
    tag=(tag&0x1f)|(len(first_out)<<5)
    return bytes([tag&0xff,(tag>>8)&0xff,(tag>>16)&0xff])+vp8[3:10]+first_out+body

def rewrite_file(data, **kw):
    assert data[:4]==b'RIFF' and data[8:12]==b'WEBP'
    out=bytearray(); i=12
    while i+8<=len(data):
        cid=data[i:i+4]; sz=struct.unpack('<I',data[i+4:i+8])[0]; pl=data[i+8:i+8+sz]
        if cid==b'VP8 ': pl=transcode(pl, **kw)
        out+=cid+struct.pack('<I',len(pl))+pl+(b'\0' if len(pl)&1 else b'')
        i+=8+sz+(sz&1)
    return b'RIFF'+struct.pack('<I',len(out)+4)+b'WEBP'+bytes(out)
