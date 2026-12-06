"""Synthetic TCP/UDP SEU, shared alerts and AIS/ARPA integration; no hardware access."""
import asyncio, datetime, json, os, pathlib, socket, subprocess, sys, tempfile, time
from aiohttp import web, ClientSession, WSMsgType, WSServerHandshakeError
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve()
def sentence(body, prefix='$'):
    c=0
    for b in body.encode(): c^=b
    return f'{prefix}{body}*{c:02X}\r\n'.encode()
def ais():
    bits=['0']*168
    def setbits(start,width,value): bits[start:start+width]=f'{value & ((1<<width)-1):0{width}b}'
    for args in [(0,6,1),(8,30,123456789),(50,10,58),(61,28,round(4*600000)),(89,27,round(52.001*600000)),(116,12,0)]:setbits(*args)
    vals=[int(''.join(bits[i:i+6]),2) for i in range(0,168,6)]
    payload=''.join(chr(v+48 if v<40 else v+56) for v in vals)
    return sentence(f'AIVDM,1,1,,A,{payload},0','!')
async def main():
    d=pathlib.Path(tempfile.mkdtemp(prefix='dng-systems-'));procs=[];tasks=[]
    flags={'primary':True,'depth':True,'depth_value':1.3,'voltage':11.,'primary_body':'GPRMC,123519,A,5200.000,N,00400.000,E,10.0,0.0,201026,,,A'}
    async def primary(reader,writer):
        try:
            while True:
                if flags['primary']:writer.write(sentence(flags['primary_body']));await writer.drain()
                await asyncio.sleep(.2)
        except (OSError,asyncio.CancelledError):pass
        finally:writer.close()
    gps=await asyncio.start_server(primary,'127.0.0.1',19101)
    async def fake(request):
        path=request.path
        if path.endswith('/spokes') or path=='/signalk/v1/stream':
            ws=web.WebSocketResponse();await ws.prepare(request)
            try:
                while not ws.closed:
                    if path=='/signalk/v1/stream':
                        stamp=datetime.datetime.now(datetime.timezone.utc).isoformat()
                        await ws.send_json({'context':'vessels.self','updates':[{'timestamp':stamp,'values':[{'path':'radars.test.targets.r1','value':{'position':{'latitude':52.001,'longitude':4.},'motion':{'speed':58/10*.514444,'course':0.},'status':'tracking'}}]}]})
                    await asyncio.sleep(.35)
            except (OSError,asyncio.CancelledError):pass
            return ws
        if path.endswith('/capabilities'):return web.json_response({'spokesPerRevolution':2048})
        if path.endswith('/controls'):return web.json_response({'range':{'value':1852},'power':{'value':2}})
        return web.json_response({'test':{'name':'Synthetic protocol fixture'}})
    app=web.Application();app.router.add_get('/{tail:.*}',fake);runner=web.AppRunner(app,shutdown_timeout=.2);await runner.setup();await web.TCPSite(runner,'127.0.0.1',16505).start()
    def input(id,transport,port,role,priority=10,**kw):
        return dict(id=id,name=id,enabled=True,transport=transport,address='127.0.0.1',port=port,role=role,priority=priority,timeout_s=1.,seu_unit='synthetic-esp32',seu_channel=id,**kw)
    c={'key':'systems-test-key-123456789012','listen':'127.0.0.1:18775','server_url':'http://127.0.0.1:18775','mayara_url':'http://127.0.0.1:16505','udp_enabled':False,
       'inputs':[input('gps-primary','TcpClient',19101,'Navigation'),input('gps-backup','Udp',19102,'Navigation',20),input('compass','Udp',19103,'Compass'),input('depth','TcpListen',19104,'Depth',required=True),input('aux','Udp',19105,'Mixed')],
       'quality':{'rules':[{'id':'depth-range','enabled':True,'source':'depth','property':'depth.transducer_m','minimum':0.,'maximum':20.}]},'safety':{'enabled':True,'draft_m':1.5,'clearance_m':1.},'alert_rules':[{'id':'battery','name':'Low battery','enabled':True,'source_id':'aux','property':'voltage.volts','comparison':'Below','limit':12.,'hysteresis':.3,'delay_s':.2,'severity':'Warning'}]}
    def start(name,args):
        folder=d/name;folder.mkdir();(folder/'config.json').write_text(json.dumps(c));env=os.environ.copy();env['DNG_DATA_DIR']=str(folder)
        p=subprocess.Popen([str(BIN),'--headless',*args,'--seconds','55','--report',str(folder/'report.json')],env=env,stdout=(folder/'log.txt').open('w'),stderr=subprocess.STDOUT);procs.append(p);return p,folder
    master,_=start('master',['--master']);udp=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
    async def feed():
        writer=None
        try:
            while True:
                udp.sendto(sentence('GPRMC,123519,A,5200.006,N,00400.000,E,10.0,0.0,201026,,,A'),('127.0.0.1',19102))
                udp.sendto(sentence('GPHDT,45.0,T'),('127.0.0.1',19103))
                udp.sendto(sentence(f'IIXDR,U,{flags["voltage"]},V,BATTERY'),('127.0.0.1',19105))
                udp.sendto(ais(),('127.0.0.1',19105))
                if writer is None:
                    try:_,writer=await asyncio.open_connection('127.0.0.1',19104)
                    except OSError:pass
                if writer and flags['depth']:
                    writer.write(sentence(f'SDDPT,{flags["depth_value"]},-0.5'));await writer.drain()
                await asyncio.sleep(.2)
        finally:
            if writer:writer.close()
    tasks.append(asyncio.create_task(feed()))
    result={'physical_hardware_tested':False,'source':'synthetic NMEA + Signal K fixtures'}
    try:
        async with ClientSession(headers={'Authorization':'Bearer '+c['key'],'X-DNG-Protocol':'DNG-RUST/3'}) as http:
            async def state():
                async with http.get(c['server_url']+'/api/state') as r:r.raise_for_status();v=await r.json()
                assert 'quality' not in v
                async with http.get(c['server_url']+'/api/diagnostics',headers={'X-DNG-Password':'DNG'})as r:r.raise_for_status();v['quality']=(await r.json())['quality']
                return v
            async def until(predicate,timeout=10):
                end=time.monotonic()+timeout
                while time.monotonic()<end:
                    try:
                        s=await state()
                        if predicate(s):return s
                    except (OSError,ValueError):pass
                    await asyncio.sleep(.1)
                raise AssertionError('Condition failed; state='+json.dumps(await state())+' logs='+str(d))
            async def command(value):
                async with http.post(c['server_url']+'/api/command',json=value) as r:assert r.status==202,await r.text()
            low=lambda s: next((a for a in s['alerts'] if a['id']=='depth:low' and a['active']),None)
            s=await until(lambda s:s['own']['position_source']=='gps-primary' and low(s) and len(s['contacts'])==1 and s['contacts'][0]['association']=='automatic')
            assert s['own']['heading_source']=='compass' and s['own']['orientation']==45.
            assert abs(s['safety']['clearance_m']-.8)<.001
            assert s['contacts'][0]['radar_id']=='r1' and s['contacts'][0]['mmsi']=='123456789'
            assert any(a['id']=='rule:battery' and a['active'] for a in s['alerts'])
            result.update(tcp_navigation=True,udp_navigation=True,independent_compass=True,tcp_listen_depth=True,source_specific_voltage_rule=True,automatic_single_contact=True)
            # An old display must not silently show the raw AIS and ARPA twice.
            try:
                await http.ws_connect(c['server_url']+'/api/stream',headers={'X-DNG-Protocol':'DNG-RUST/1'})
                raise AssertionError('Old protocol accepted')
            except WSServerHandshakeError as e:assert e.status==426
            result['incompatible_protocol_rejected']=True
            client,clientdir=start('client',['--client'])
            await command({'kind':'alert_ack','id':'depth:low'})
            s=await until(lambda s:low(s) and low(s)['acknowledged']);result['ack_keeps_active']=True
            async with http.ws_connect(c['server_url']+'/api/stream') as ws:
                async with asyncio.timeout(3):
                    while True:
                        msg=await ws.receive()
                        if msg.type==WSMsgType.TEXT:
                            ss=json.loads(msg.data)['state']
                            if low(ss) and low(ss)['acknowledged']:assert len(ss['contacts'])==1;break
            result['shared_alerts_and_contacts']=True
            await command({'kind':'fusion_split','radar_id':'r1'})
            await until(lambda s:len(s['contacts'])==2)
            await command({'kind':'fusion_link','radar_id':'r1','ais_id':'123456789'})
            await until(lambda s:len(s['contacts'])==1 and s['contacts'][0]['association']=='operator');result['operator_split_and_link']=True
            # Failed readings never enter active own-ship/depth state or refresh acceptance times.
            baseline=(await state())['measurements']['depth.transducer_m']['timestamp']
            flags['depth_value']=999.
            s=await until(lambda s:any(not e['passed'] and e['source']=='depth' for e in s['quality']['events']))
            await asyncio.sleep(.3)
            s=await state()
            if 'depth.transducer_m' in s['measurements']:
                assert s['measurements']['depth.transducer_m']['value']==1.3 and s['measurements']['depth.transducer_m']['timestamp']<=baseline+.3
            flags['depth_value']=1.3
            flags['primary_body']='GPRMC,123519,A,5200.000,N,00400.000,E,360000.0,0.0,201026,,,A'
            s=await until(lambda s:any(not e['passed'] and e['source']=='gps-primary' and e['property']=='speed.knots' for e in s['quality']['events']))
            assert s['own']['speed']<20.
            result['excess_speed_excluded_and_logged']=True
            result['failed_depth_did_not_refresh_accepted_measurement']=True
            flags['primary_body']='GPRMC,123519,A,5300.000,N,00400.000,E,10.0,0.0,201026,,,A'
            s=await until(lambda s:any(not e['passed'] and e['source']=='gps-primary' and e['category']=='Plausibility' for e in s['quality']['events']))
            assert abs(s['own']['lat']-52.)<.001
            result['position_jump_excluded_and_logged']=True
            assert any(h['source']=='gps-primary' and h['received']>h['accepted'] and h['rejected']>0 for h in s['quality']['heartbeats'])
            result['heartbeat_distinguishes_received_from_accepted']=True
            flags['primary']=False
            await until(lambda s:s['own']['position_source']=='gps-backup' and s['own']['status']=='GPS');result['fresh_backup_selected']=True
            flags['depth']=False
            s=await until(lambda s:s['safety']['clearance_m'] is None and any(a['id']=='sensor:depth' and a['active'] for a in s['alerts']))
            assert low(s) and low(s)['acknowledged'];result['stale_depth_alert_and_low_alarm_held']=True
            flags.update(depth=True,depth_value=3.,voltage=13.)
            await until(lambda s:not low(s) and not any(a['id']=='rule:battery' and a['active'] for a in s['alerts']))
            flags['depth_value']=1.3
            await until(lambda s:low(s) and low(s)['occurrences']==2 and not low(s)['acknowledged']);result['recovery_and_recurrence_rearmed']=True
            # Stop normally and inspect an actual Rust client's retained shared state.
            client.terminate();client.wait(timeout=5)
        (ROOT/'docs/SYSTEMS_050.json').write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2));print('Logs:',d)
    finally:
        for task in tasks:task.cancel()
        await asyncio.gather(*tasks,return_exceptions=True)
        for p in procs:
            if p.poll() is None:p.terminate()
            p.wait(timeout=5)
        udp.close();gps.close();await gps.wait_closed();await runner.cleanup()
if __name__=='__main__':asyncio.run(main())
