"""Exercise demo position and range through the authenticated server API."""
import asyncio,json,os,pathlib,struct,subprocess,sys,tempfile
from aiohttp import ClientSession,WSMsgType
async def main():
 root=pathlib.Path(tempfile.mkdtemp(prefix='dng-demo-'));env=os.environ.copy();env['DNG_DATA_DIR']=str(root)
 (root/'config.json').write_text(json.dumps({'demo':True,'udp_enabled':False,'managed':False,'listen':'127.0.0.1:18786','key':'demo-check-key-123456789'}))
 p=subprocess.Popen([sys.argv[1],'--seconds','25'],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 try:
  async with ClientSession(headers={'Authorization':'Bearer demo-check-key-123456789','X-DNG-Protocol':'DNG-RUST/3'}) as http:
   async def state():
    async with http.get('http://127.0.0.1:18786/api/state') as r:r.raise_for_status();return await r.json()
   async def until(f):
    for _ in range(80):
     try:
      s=await state()
      if f(s):return s
     except OSError:pass
     await asyncio.sleep(.05)
    raise AssertionError('State did not converge')
   async def command(v,expected=202):
    async with http.post('http://127.0.0.1:18786/api/command',json=v)as r:assert r.status==expected,(r.status,await r.text())
   await until(lambda s:s.get('demo_position')==[52.,4.])
   async with http.ws_connect('http://127.0.0.1:18786/api/stream')as ws:
    for range_m in (7408.0,926.0):
     await command({'kind':'control','id':'range','value':{'value':range_m}})
     async def frame():
      async for m in ws:
       if m.type==WSMsgType.BINARY:
        b=m.data
        if b[:4]==b'DNG2':b=b[5+b[4]:]
        if b[:4]==b'DNG1' and struct.unpack('>I',b[8:12])[0]==int(range_m):return b
     assert await asyncio.wait_for(frame(),3)
   await command({'kind':'demo_position','latitude':-33.9,'longitude':151.2})
   await until(lambda s:s['own']['lat']==-33.9 and s['own']['lon']==151.2)
   await asyncio.sleep(.3)
   assert (await state())['own']['lat']==-33.9
   await command({'kind':'control','id':'power','value':{'value':1}})
   await command({'kind':'demo_position','latitude':51.5,'longitude':-0.1})
   await until(lambda s:s['own']['lat']==51.5 and s['own']['lon']==-0.1)
   await command({'kind':'demo_position','latitude':100.,'longitude':0.},400)
   print(json.dumps({'decimal_ranges_in_video':[7408,926],'manual_position_survives_spokes':True,'position_updates_in_standby':True,'invalid_latitude_rejected':True,'maintenance_password_needed':False},indent=2))
 finally:
  p.terminate();p.wait(timeout=10)
asyncio.run(main())
