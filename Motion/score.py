"""Original 120 BPM stereo score. Run with Python + numpy in the project directory."""
import numpy as np, wave
sr=48000
out=np.zeros((40*sr,2))
rng=np.random.default_rng(274)
def add(s,y,g=.2,p=.5):
    i=round(s*sr);y=y[:len(out)-i]*g
    out[i:i+len(y)] += np.stack([np.sqrt(1-p)*y,np.sqrt(p)*y],1)
def time(d):return np.arange(int(sr*d))/sr
def osc(note,t):return (440*2**((note-69)/12))*np.pi*2*t
def ping(s,n,g,p):
    t=time(1.55);x=osc(n,t);y=(np.sin(x+.55*np.exp(-16*t)*np.sin(2*x))+.37*np.sin(x*2.002)+.12*np.sin(3*x))*np.exp(-4.6*t)*(1-np.exp(-220*t))
    add(s,y,g,p);add(s+.375,y,.23*g,1-p)
for bar in range(20):
    s=bar*2
    ch=[[38,57,60,64,65],[34,53,57,60,62],[41,57,60,64,67],[36,55,59,62,64]][bar%4]
    if bar==19:ch=[38,57,60,64,65]
    for j,n in enumerate(ch[1:]):
        t=time(3.15);x=osc(n,t)
        add(s,(np.sin(x)+np.sin(x*1.003))*(1-np.exp(-5*t))*np.exp(-.9*t)*np.minimum(1,(3.15-t)*5),.058,.12+j*.24)
    for j in range(8):
        if bar in [0,19] and j>0:continue
        if j in [0,3,4,6] or bar in range(5,16):
            ping(s+j*.25,ch[[1,2,4,3,2,1,3,4][j]]+(12 if j%4 or not bar%3 else 0),.084 if j else .136,.22+j%3*.27)
    for j in [0,1.25]:
        if bar==19 and j:continue
        t=time(.85);x=osc(ch[0],t)
        add(s+j,(np.sin(x)+.24*np.sin(2*x))*np.sin(np.pi*t/.85)**.6,.235)
    if bar>=2 and bar<19:
        for j in range(4):
            t=time(.41);add(s+j*.5,np.sin(2*np.pi*(48*t+2.65*(1-np.exp(-36*t))))*np.exp(-11*t),.48)
            t=time(.09);a=rng.standard_normal(len(t));add(s+j*.5+.25,np.diff(a,prepend=0)*np.exp(-63*t),.037,.25+.45*(j%2))
            if j%2:
                t=time(.18);a=rng.standard_normal(len(t));add(s+j*.5,(a+np.sin(1280*t))*np.exp(-26*t),.064)
for s in range(4,40,4):
    t=time(1.15);n=rng.normal(size=len(t));a=np.convolve(n,np.ones(18)/18,'same');add(s-.75,a*np.exp(-np.abs(t-.75)*5),.24,.7);ping(s,86,.09,.3)
out*=np.clip((40-np.arange(len(out))/sr)/1.25,0,1)[:,None]
out=np.tanh(out*1.36)
with wave.open('assets/flow.wav','wb') as f:
    f.setparams((2,2,sr,0,'NONE','not compressed'));f.writeframes((out*27300).astype('<i2').tobytes())