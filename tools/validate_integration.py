"""Validate only synthetic data/official Mayara emulator. Never selects hardware.
Python aiohttp is a developer-test dependency, not an application dependency.
"""
import asyncio,json,os,pathlib,socket,subprocess,sys,tempfile,time
import aiohttp
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve()
MAYARA=pathlib.Path(sys.argv[2]).resolve() if len(sys.argv)>2 else None
async def main():
    folder=pathlib.Path(tempfile.mkdtemp(prefix='dng-rust-validation-'));processes=[]
    c={'key':'integration-only-key-1234567890','listen':'127.0.0.1:18765','server_url':'http://127.0.0.1:18765','mayara_url':'http://127.0.0.1:16502','udp_port':11010,'demo':MAYARA is None}
    evidence={'source':'official Mayara emulator' if MAYARA else 'Rust synthetic simulator','physical_radar_tested':False}
    def start(name,args,config):
        d=folder/name;d.mkdir();(d/'config.json').write_text(json.dumps(config));env=os.environ.copy();env['DNG_DATA_DIR']=str(d)
        p=subprocess.Popen([str(BIN),*args,'--report',str(d/'report.json')],env=env,stdout=(d/'process.log').open('w'),stderr=subprocess.STDOUT);processes.append(p);return p,d
    try:
        if MAYARA:
            processes.append(subprocess.Popen([str(MAYARA),'--emulator','--static-position','52.964','4.765','25','-p','16502','--no-mdns'],stdout=(folder/'mayara.log').open('w'),stderr=subprocess.STDOUT))
        start('master',['--headless','--master','--seconds','28'],c)
        async with aiohttp.ClientSession(headers={'Authorization':'Bearer '+c['key'],'X-DNG-Protocol':'DNG-RUST/3'}) as http:
            async def state():
                async with http.get(c['server_url']+'/api/state') as r:r.raise_for_status();return await r.json()
            for _ in range(120):
                try:
                    s=await state()
                    if s['online'] and s['last_video']>0:break
                except (OSError,aiohttp.ClientError):pass
                await asyncio.sleep(.1)
            else:raise AssertionError('No radar source video; logs: '+str(folder))
            evidence['video_from_source']=True
            async with http.get(c['server_url']+'/api/state',headers={'Authorization':'Bearer invalid'}) as r:assert r.status==401
            evidence['unauthorized_rejected']=True
            clients=[start('client'+str(i),['--headless','--client','--seconds','8'],c) for i in (1,2)]
            async with http.ws_connect(c['server_url']+'/api/stream') as a,http.ws_connect(c['server_url']+'/api/stream') as b:
                async with http.post(c['server_url']+'/api/command',json={'kind':'control','id':'range','value':{'value':1852}}) as r:assert r.status==202
                async def receive(ws):
                    frames=0
                    async with asyncio.timeout(8):
                        async for msg in ws:
                            if msg.type==aiohttp.WSMsgType.BINARY:assert msg.data[:4] in (b'DNG1',b'DNG2');frames+=1
                            elif msg.type==aiohttp.WSMsgType.TEXT:
                                if json.loads(msg.data)['state']['controls'].get('range',{}).get('value')==1852 and frames:return frames
                    raise AssertionError('No shared reported range/video')
                evidence['two_independent_video_streams']=await asyncio.gather(receive(a),receive(b))
            for power in (1,2):
                async with http.post(c['server_url']+'/api/command',json={'kind':'control','id':'power','value':{'value':power}}) as r:assert r.status==202
                for _ in range(50):
                    if (await state())['controls'].get('power',{}).get('value')==power:break
                    await asyncio.sleep(.1)
                else:raise AssertionError('No power report')
            evidence['standby_transmit_confirmed']=True
            m={'id':'shared-test','lat':52.964,'lon':4.766,'label':'QA','classification':'vessel','shared':True,'track':None}
            async with http.post(c['server_url']+'/api/command',json={'kind':'marker','marker':m}) as r:assert r.status==202
            await asyncio.sleep(.3);assert (await state())['markers'][0]['classification']=='vessel';evidence['shared_classified_marker']=True
            for p,d in clients:
                await asyncio.to_thread(p.wait,12);assert p.returncode==0
                r=json.loads((d/'report.json').read_text());assert r['state']['controls']['range']['value']==1852;assert r['state']['markers'][0]['id']=='shared-test'
            evidence['two_rust_clients_agree']=True
            if MAYARA:
                n=(await state())['own'];assert n['lat'] is not None;evidence['mayara_navigation_received']={'lat':n['lat'],'heading':n['heading']}
        (ROOT/'docs/INTEGRATION_EVIDENCE.json').write_text(json.dumps(evidence,indent=2));print(json.dumps(evidence,indent=2));print('Logs:',folder)
    finally:
        for p in reversed(processes):
            if p.poll() is None:p.terminate()
        for p in processes:
            try:p.wait(timeout=5)
            except subprocess.TimeoutExpired:p.kill();p.wait()
if __name__=='__main__':asyncio.run(main())
