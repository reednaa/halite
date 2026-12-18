import datetime, os, re, subprocess as sp, sys, time, shlex
from pathlib import Path
out=Path(__file__).resolve().parent
base=Path.cwd()
fixture=base/'fixture'
deploy='0x4e59b44847b379578588920ca78fbf26c0b4956c'
h=(out/'hash').read_text().strip()
code=(out/'code').read_text().strip()
miners=['halite','saltmill','vanity','1miner']
groups={'cpu':miners,'gpu':miners,'both':miners[:2],'opencl':['1miner']}
def command(m,b,p):
    exe=str(base/m/'target/release'/m)
    t=' --threads 10' if b in ('cpu','both') else ''
    if m=='halite': args=f'--deployer {deploy} --init-code-hash {h} --prefix {p} --start 0 --backend {b} --no-tui'+t
    if m=='saltmill':
        args=f'--scheme create2 --factory {deploy} --guard none --init-code-hash {h} --seed 00000000 --prefix {p} --compute '+('hybrid' if b=='both' else b)+t
        if b!='cpu': args+=' --backend metal'
    if m=='vanity': args=f'--backend {b} --mode first-match'
    if m=='1miner':
        args=f'create2 --deployer {deploy} --init-code-hash {h} --exact {p} --backend '+('metal' if b=='gpu' else b)+t
        if p=='cafe': args+=' --seconds 1'
    return [exe]+args.split()
def setup(m,b,d):
    prefix='deadbeefcafebabe' if d else 'cafe'
    cmd=command(m,b,prefix)
    env=dict(PREFIX=prefix,MEASURE=str(d),RAYON_NUM_THREADS='10')
    return cmd,dict(os.environ,**env),' '.join(k+'='+v for k,v in env.items())+' '+shlex.join(cmd)
def check(m,b):
    cmd,env,label=setup(m,b,0)
    r=sp.run(cmd,env=env,cwd=fixture,stdout=sp.PIPE,stderr=sp.STDOUT,text=True,timeout=45)
    log=r.stdout
    path=out/f'{m}-{b}-check.log'
    path.write_text(label+'\n'+log[:1800])
    if r.returncode: raise ValueError(log[:500])
    salt=re.search(r'0x[0-9a-f]{64}\b',log,re.I)
    if m=='vanity': salt=re.search(r'Salt:\s+(0x\w+)',log)[1]
    else: salt=salt[0]
    addr=re.search(r'0xcafe[0-9a-f]{36}\b',log,re.I)[0]
    cast=['cast','create2','--deployer',deploy,'--init-code',code,'--salt',salt]
    verified=sp.check_output(cast,text=True).strip()
    assert verified.split()[0].lower()==addr.lower(),(addr,verified)
    with path.open('a') as f: print('\n',shlex.join(cast),verified,sep='\n',file=f)
    print(m,b,verified,flush=True)
def stamp():
    return datetime.datetime.now(datetime.timezone.utc).isoformat()
def state():
    return sp.check_output(['./thermal'],text=True).strip(), 'AC Power' in sp.check_output(['pmset','-g','batt'],text=True)
def trial(m,b,i):
    path=out/f'{m}-{b}-{i}.log'
    d=60
    if path.exists() and 'VALID END' in path.read_text(): return
    if path.exists(): path.rename(path.with_suffix('.partial'+str(time.time_ns())))
    cmd,env,label=setup(m,b,d)
    for attempt in range(3):
        time.sleep(10)
        while state()!=('0',True): time.sleep(10)
        print(stamp(),path.name,flush=True)
        with path.open('w') as f:
            print(stamp(),label,file=f,flush=True)
            valid=True
            points=[]
            proc=sp.Popen(cmd,env=env,cwd=fixture,stdout=sp.PIPE,stderr=sp.STDOUT,text=True)
            import threading
            timer=threading.Timer(d+60,proc.kill)
            timer.start()
            for line in proc.stdout:
                f.write(line)
                if 'POINT ' in line:
                    points.append(int(line.split()[1]))
                    thermal,ac=state()
                    print(stamp(),'thermal',thermal,'AC',ac,file=f,flush=True)
                    valid &= ac
                if re.search('0xdeadbeefcafebabe[a-f0-9]{24}|fallback|UNVERIFIED',line,re.I): valid=False
            timer.cancel()
            rc=proc.wait()
            if rc==0 and valid and points==[0,10,20,30,60]:
                print('VALID END',stamp(),file=f)
                return
            print('INVALID',rc,stamp(),file=f)
        path.rename(path.with_suffix('.invalid'+str(time.time_ns())))
    raise RuntimeError(path)
if __name__=='__main__':
    for b,ms in groups.items():
        if sys.argv[1]=='check':
            for m in ms:
                try: check(m,b)
                except Exception as e: print('FAILED',m,b,e,flush=True)
        else:
            for i in range(1,4):
                for m in ms[i-1:]+ms[:i-1]: trial(m,b,i)
