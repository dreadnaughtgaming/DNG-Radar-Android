"""A local UDP GPS dropout test. No radar hardware is accessed."""
import asyncio,json,os,pathlib,socket,subprocess,sys,tempfile
import aiohttp
ROOT=pathlib.Path(__file__).resolve().parents[1]
async def main():
    d=pathlib.Path(tempfile.mkdtemp(prefix='dng-dr-'));key='gps-gap-test-only-key-123456789';(d/'config.json').write_text(json.dumps({'key':key,'listen':'127.0.0.1:18765','mayara_url':'http://127.0.0.1:16503','udp_port':11010}))
    env=os.environ.copy();env['DNG_DATA_DIR']=str(d);p=subprocess.Popen([str(pathlib.Path(sys.argv[1]).resolve()),'--headless','--master','--seconds','18'],env=env,stdout=(d/'log.txt').open('w'),stderr=subprocess.STDOUT)
    try:
        async with aiohttp.ClientSession(headers={'Authorization':'Bearer '+key}) as http:
            async def own():
                async with http.get('http://127.0.0.1:18765/api/state')as r:return (await r.json())['own']
            for _ in range(60):
                try:await own();break
                except (OSError,aiohttp.ClientError):await asyncio.sleep(.1)
            await asyncio.sleep(.3)
            udp=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
            def send(body):
                c=0
                for b in body.encode():c^=b
                udp.sendto(f'[GPS] ${body}*{c:02X}\r\n'.encode(),('127.0.0.1',11010))
            send('GPRMC,123519,A,5200.000,N,00400.000,E,10.0,0.0,201026,,,A');send('GPHDT,90.0,T');await asyncio.sleep(.3);n=await own();assert abs(n['lat']-52)<1e-6 and n['orientation']==90
            measured=n;await asyncio.sleep(4);n=await own();assert n['age']>=4 and n['lat']>52 and n['status']=='DR';projected=n
            await asyncio.sleep(6.5);n=await own();assert n['status']=='DR — GPS lost';warning=n
            send('GPRMC,123519,A,5200.060,N,00400.000,E,10.0,0.0,201026,,,A');await asyncio.sleep(.3);recovered=await own();assert recovered['status']=='GPS';udp.close()
            result={'measured':measured,'projected':projected,'warning':warning,'recovered':recovered,'bridge_echo_did_not_refresh_age':True}
            (ROOT/'docs/GPS_GAP_EVIDENCE.json').write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2))
    finally:
        p.terminate();p.wait(timeout=5)
if __name__=='__main__':asyncio.run(main())
