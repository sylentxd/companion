"""Makes the unlock sounds in this folder (main.rs: play). Run: python make.py"""
import math, random, struct, wave, sys, os
R = 44100; out = os.path.dirname(os.path.abspath(__file__)); random.seed(7)
def buf(ms): return [0.0]*int(R*ms/1000)
def add(dst, at_ms, src, gain=1.0):
    st = int(R*at_ms/1000)
    if st+len(src) > len(dst): dst.extend([0.0]*(st+len(src)-len(dst)))
    for i, v in enumerate(src): dst[st+i] += v*gain
    return dst
def note(f, ms, partials=((1,1),), decay=0.3, attack=0.003, bend=0.0, fm=None):
    n = int(R*ms/1000); s = []
    for i in range(n):
        t = i/R; env = min(1, t/attack)*math.exp(-t/decay)*min(1, (n-i)/(R*0.02))
        ff = f*(1+bend*(1-math.exp(-t/0.03)))
        mod = fm[1]*math.exp(-t/fm[2])*math.sin(2*math.pi*ff*fm[0]*t) if fm else 0
        s.append(env*sum(a*math.exp(-t*k*1.5)*math.sin(2*math.pi*ff*m*t+mod) for k,(m,a) in enumerate(partials)))
    return s
def pluck(f, ms, bright=0.5):
    n = int(R*ms/1000); p = int(R/f); ring = [random.uniform(-1,1) for _ in range(p)]; s = []
    for i in range(n):
        v = ring[i % p]; nxt = ring[(i+1) % p]; ring[i % p] = (v*(1-bright)+nxt*bright)*0.996; s.append(v*0.6)
    return s
def noise_swoosh(ms):
    n = int(R*ms/1000); s = []; lp = 0
    for i in range(n):
        x = i/n; a = 0.02+0.25*x; lp += a*(random.uniform(-1,1)-lp); s.append(lp*math.sin(math.pi*x)*0.5)
    return s
def reverb(s, wet=0.25, tail_ms=600):
    s = s + buf(tail_ms); out = s[:]
    for d, g in ((0.0297,0.55),(0.0371,0.5),(0.0411,0.45),(0.0437,0.42)):
        k = int(R*d); comb = [0.0]*len(s)
        for i in range(len(s)): comb[i] = s[i] + (comb[i-k]*g if i >= k else 0)
        for i in range(len(s)): out[i] += comb[i]*wet/4
    return out
def echo(s, ms=140, g=0.35, times=3):
    o = s[:]
    for k in range(1, times+1): add(o, ms*k, s, g**k)
    return o
def norm(s, peak=0.6):
    m = max(abs(v) for v in s) or 1; return [v/m*peak for v in s]
GLASS = ((1,1),(2.32,0.4),(4.25,0.2),(6.63,0.08))
MARIMBA = ((1,1),(3.93,0.25),(9.2,0.05))
SOUNDS = {
 "pluck":   reverb(add(pluck(1046.5,500,0.5), 120, pluck(1568,700,0.5)), 0.2),
 "taptap":  reverb(add(add(note(1500,60,((1,1),(2.7,0.5)),0.015,0.001),90,note(1700,60,((1,1),(2.7,0.5)),0.015,0.001)),200,note(2349,700,GLASS,0.22))),
 "sunrise": reverb(add(add(note(784,250,MARIMBA,0.1),130,note(1046.5,250,MARIMBA,0.1)),260,note(1568,1100,GLASS,0.35)),0.3,800),
}
for name, s in SOUNDS.items():
    with wave.open(os.path.join(out, name+".wav"), "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(R)
        w.writeframes(b"".join(struct.pack("<h", int(max(-1,min(1,v))*32767)) for v in norm(s)))
print("ok")
