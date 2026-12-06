"""Two synthetic radar APIs with deliberately identical track IDs; never selects hardware."""
import asyncio,datetime,json,os,pathlib,struct,subprocess,sys,tempfile,time
from aiohttp import web,ClientSession,WSMsgType
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve()
BASE='/signalk/v2/api/vessels/self/radars'
def var(v):
 b=bytearray()
 while v>=128:b.append((v&127)|128);v>>=7
 b.append(v);return bytes(b)
def field(k,v):return var(k<<3)+var(v)
def video(angle,range):
 samples=bytes([0]*100+[200]*30+[0]*126)
 sub=field(1,angle)+field(2,angle)+field(3,range)+field(4,int(time.time()*1000))+var(5<<3|2)+var(len(samples))+samples
 return var(2<<3|2)+var(len(sub))+sub
async def main():
 folder=pathlib.Path(tempfile.mkdtemp(prefix='dng-multi-'));processes=[]
 acquired={}
 controls={i:{'range':{'value':v},'power':{'value':2},'mode':{'value':0}} for i,v in [('A',1852),('B',3704)]}
 async def handler(r):
  path=r.path
  if path==BASE:return web.json_response({'radars':{id:{'name':'Test dome '+id,'model':'HALO24','radarIpAddress':'192.0.2.24'} for id in controls}})
  id=path[len(BASE)+1:].split('/')[0] if path.startswith(BASE+'/') else None
  if path.endswith('/targets') and r.method=='POST':
   acquired[id]={'point':await r.json(),'time':time.time()};return web.json_response({'targetId':0,'radarId':id})
  if path.endswith('/capabilities'):
   return web.json_response({'spokesPerRevolution':1024,'hasDualRange':True,'minRange':50,'maxRange':177792 if id=='A' else 44448,'supportedRanges':[50,1852,3704,7408,44448,88896,177792],'controls':{'mode':{'descriptions':{'0':'Custom','1':'Harbor','5':'Bird'} if id=='A' else {'0':'Custom','9':'Bird'},'validValues':[0,1,5] if id=='A' else [0,9]}}})
  if path.endswith('/controls'):return web.json_response(controls[id])
  if r.method=='PUT':
   controls[id][path.split('/')[-1]]=await r.json();return web.json_response({'accepted':True})
  ws=web.WebSocketResponse();await ws.prepare(r)
  try:
   if path.endswith('/spokes'):
    angle=0
    while not ws.closed:
     await ws.send_bytes(video(angle,controls[id]['range']['value']));angle=(angle+16)%1024;await asyncio.sleep(.02)
   else:
    while not ws.closed:
     values=[]
     for antenna in controls:
      values.extend([{'path':f'radars.{antenna}.controls.{k}','value':v} for k,v in controls[antenna].items()])
      values.append({'path':f'radars.{antenna}.targets.r1','value':{'position':{'latitude':52.001 if antenna=='A' else 52.002,'longitude':4.},'motion':{'course':0.,'speed':0.},'status':'tracking'}})
     for antenna,a in acquired.items():
      values.append({'path':f'radars.{antenna}.targets.new1','value':{'position':{'latitude':a['point']['latitude']+min(time.time()-a['time'],20)*0.000005,'longitude':a['point']['longitude']},'motion':{'course':0.,'speed':0.5},'status':'tracking'}})
     values.extend([{'path':'navigation.position','value':{'latitude':52.,'longitude':4.}},{'path':'navigation.headingTrue','value':0.}])
     await ws.send_json({'context':'vessels.self','updates':[{'timestamp':datetime.datetime.now(datetime.timezone.utc).isoformat(),'values':values}]});await asyncio.sleep(.2)
  except (OSError,asyncio.CancelledError):pass
  return ws
 app=web.Application();app.router.add_route('*','/{tail:.*}',handler);runner=web.AppRunner(app,shutdown_timeout=.2);await runner.setup();await web.TCPSite(runner,'127.0.0.1',16507).start()
 c={'key':'multi-radar-test-key-123456789','listen':'127.0.0.1:18785','server_url':'http://127.0.0.1:18785','mayara_url':'http://127.0.0.1:16507','udp_enabled':False}
 def start(name,args,seconds):
  d=folder/name;d.mkdir();(d/'config.json').write_text(json.dumps(c));env=os.environ.copy();env['DNG_DATA_DIR']=str(d)
  role_bin=BIN.with_name('Server' if name=='master' else 'Client')
  if not role_bin.exists():role_bin=BIN
  p=subprocess.Popen([str(role_bin),'--headless',*args,'--seconds',str(seconds),'--report',str(d/'report.json')],env=env,stdout=(d/'log.txt').open('w'),stderr=subprocess.STDOUT);processes.append(p);return p,d
 start('master',['--master'],40)
 result={'source':'two synthetic Mayara-compatible radar APIs','physical_hardware_tested':False}
 try:
  async with ClientSession(headers={'Authorization':'Bearer '+c['key'],'X-DNG-Protocol':'DNG-RUST/3'}) as http:
   async def state():
    async with http.get(c['server_url']+'/api/state') as r:r.raise_for_status();return await r.json()
   async def until(pred):
    for _ in range(120):
     try:
      s=await state()
      if pred(s):return s
     except (OSError,ValueError):pass
     await asyncio.sleep(.1)
    raise AssertionError('Not ready: '+json.dumps(await state())+' logs '+str(folder))
   s=await until(lambda s:len(s['radars'])==2 and all(r['last_video']>0 and 'r1' in r['tracks'] for r in s['radars'].values()))
   assert 'quality' not in s
   for endpoint in ('logs','diagnostics'):
    for headers,status in [({},403),({'X-DNG-Password':'incorrect'},403),({'X-DNG-Password':'DNG'},200),({'Authorization':'Bearer invalid','X-DNG-Password':'DNG'},401)]:
     async with http.get(c['server_url']+'/api/'+endpoint,headers=headers)as reply:assert reply.status==status
   async with http.get(c['server_url']+'/api/diagnostics',headers={'X-DNG-Password':'DNG'})as reply:
    diag=await reply.json();assert diag['quality']['heartbeats'] and 'Server' in diag['channels']
   async with http.ws_connect(c['server_url']+'/api/stream')as ws:
    async with asyncio.timeout(4):
     while True:
      msg=await ws.receive()
      if msg.type==WSMsgType.TEXT:
       payload=json.loads(msg.data)['state'];assert 'quality' not in payload and 'logs' not in payload;break
   result['operator_HTTP_and_websocket_exclude_diagnostics']=True
   result['both_diagnostic_endpoints_require_key_and_maintenance_password']=True
   assert s['radars']['A']['tracks']['r1']['position']['latitude']==52.001 and s['radars']['B']['tracks']['r1']['position']['latitude']==52.002
   result['same_track_ids_remain_isolated']=True
   async with http.get(c['server_url']+'/api/config')as r:assert r.status==401
   async with http.get(c['server_url']+'/api/config',headers={'X-DNG-Password':'wrong'})as r:assert r.status==401
   async with http.get(c['server_url']+'/api/config',headers={'X-DNG-Password':'DNG'})as r:
    assert r.status==200;setup=await r.json()
   setup['quality']['rules']=[{'id':'depth-check','enabled':True,'source':'*','property':'depth.transducer_m','minimum':0.5,'maximum':80.}]
   setup['safety']['draft_m']=2.;setup['safety']['beam_m']=6.
   async with http.post(c['server_url']+'/api/config',json=setup)as r:assert r.status==401
   async with http.post(c['server_url']+'/api/config',json=setup,headers={'X-DNG-Password':'DNG'})as r:assert r.status==202,await r.text()
   await asyncio.sleep(.3)
   async with http.get(c['server_url']+'/api/config',headers={'X-DNG-Password':'DNG'})as r:assert (await r.json())['quality']['rules'][0]['maximum']==80.
   result['remote_maintenance_requires_password_and_persists']=True
   clients=[start('client'+str(i),['--client'],12) for i in (1,2)]
   async def command(v):
    async with http.post(c['server_url']+'/api/command',json=v)as r:assert r.status==202,await r.text()
   async def write(source,ctrl,v,status):
    async with http.post(c['server_url']+'/api/command',json={'kind':'control','antenna_id':source,'id':ctrl,'value':{'value':v}})as reply:assert reply.status==status,(ctrl,v,reply.status,await reply.text())
   await write('','range',1852,400)
   await write('A','range',177792,400);await write('A','range',88896,202)
   await until(lambda s:s['radars']['A']['controls']['range']['value']==88896)
   await write('B','range',88896,400);await write('A','mode',5,202);await write('B','mode',9,202)
   await until(lambda s:s['radars']['A']['controls']['mode']['value']==5 and s['radars']['B']['controls']['mode']['value']==9)
   await write('A','range',88896,400);await write('A','range',44448,202)
   await write('B','mode',1,400);await write('A','mode',1,202);await write('A','antennaHeight',18,403)
   await until(lambda s:s['radars']['A']['controls']['mode']['value']==1 and s['radars']['B']['controls']['mode']['value']==9)
   assert controls['A']['mode']['value']==1 and controls['B']['mode']['value']==9 and 'antennaHeight' not in controls['A']
   result['halo24_48NM_and_lower_driver_ceiling_enforced']=True;result['both_bird_same_dome_24NM_ceiling']=True
   result['per_source_factory_modes_and_installation_control_permissions']=True
   await command({'kind':'control','antenna_id':'A','id':'range','value':{'value':7408}})
   await command({'kind':'control','antenna_id':'B','id':'power','value':{'value':1}})
   await until(lambda s:s['radars']['A']['controls']['range']['value']==7408 and s['radars']['B']['controls']['power']['value']==1)
   assert controls['B']['range']['value']==3704 and controls['A']['power']['value']==2
   result['physical_controls_routed_per_antenna']=True
   for antenna in ('A','B'):
    await command({'kind':'marker','antenna_id':antenna,'marker':{'id':'marker-'+antenna,'radar_id':antenna,'lat':52.001,'lon':4.,'label':antenna,'classification':'vessel','shared':True,'track':'r1'}})
   s=await until(lambda s:all(len(r['markers'])==1 for r in s['radars'].values()))
   assert s['radars']['A']['markers'][0]['id']=='marker-A' and s['radars']['B']['markers'][0]['id']=='marker-B'
   result['markers_scoped_to_antenna']=True
   marker={'id':'moving','radar_id':'A','lat':52.004,'lon':4.,'label':'Selected echo','classification':'vessel','shared':True,'track':None}
   await command({'kind':'marker','antenna_id':'A','marker':marker})
   await command({'kind':'acquire','antenna_id':'A','marker_id':'moving','latitude':52.004,'longitude':4.})
   s=await until(lambda s:s['radars']['A'].get('acquisitions',{}).get('moving',{}).get('track')=='new1')
   first=next(m['lat']for m in s['radars']['A']['markers']if m['id']=='moving')
   await until(lambda s:next(m['lat']for m in s['radars']['A']['markers']if m['id']=='moving')>first+0.000002)
   assert not s['radars']['B']['acquisitions']
   result['selected_echo_acquires_and_follows_reported_track']=True
   result['http_target_zero_is_not_used_as_track_id']=True
   await command({'kind':'marker_bind','antenna_id':'A','marker_id':'moving','track_id':'r1'})
   await until(lambda s:s['radars']['A']['acquisitions']['moving']['track']=='r1')
   result['operator_can_explicitly_attach_track']=True
   await command({'kind':'safety_arm','enabled':True})
   await until(lambda s:s['safety']['armed'])
   await command({'kind':'safety_arm','enabled':False})
   await until(lambda s:not s['safety']['armed'])
   await command({'kind':'alert_ack_all'})
   result['operator_arm_and_ack_without_maintenance_password']=True
   async with http.ws_connect(c['server_url']+'/api/stream')as ws:
    seen={}
    async with asyncio.timeout(5):
     while len(seen)<2:
      msg=await ws.receive()
      if msg.type==WSMsgType.BINARY:
       b=msg.data;assert b[:4]==b'DNG2';n=b[4];id=b[5:5+n].decode();inner=b[5+n:];assert inner[:4]==b'DNG1';seen[id]=struct.unpack('>I',inner[8:12])[0]
    assert seen=={'A':7408,'B':3704};result['simultaneous_tagged_video']=seen
   for p,d in clients:
    await asyncio.to_thread(p.wait,12);assert p.returncode==0
    r=json.loads((d/'report.json').read_text())['state'];assert r['radars']['A']['controls']['range']['value']==7408 and r['radars']['B']['controls']['range']['value']==3704
    assert [r['radars'][i]['controls']['mode']['value'] for i in ('A','B')]==[1,9]
   result['two_rust_clients_agree_on_both_radars']=True
  (ROOT/'docs/INTEGRATION_050.json').write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2));print('Logs:',folder)
 finally:
  for p in processes:
   if p.poll()is None:p.terminate()
   p.wait(timeout=5)
  await runner.cleanup()
if __name__=='__main__':asyncio.run(main())
