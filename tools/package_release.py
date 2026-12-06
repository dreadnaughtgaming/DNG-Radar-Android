"""Package compiled Windows executables, runtime and corresponding source."""
import argparse,hashlib,json,pathlib,shutil,zipfile,os
p=argparse.ArgumentParser();p.add_argument('--binaries',type=pathlib.Path,required=True);p.add_argument('--output',type=pathlib.Path,required=True);args=p.parse_args()
root=pathlib.Path(__file__).resolve().parents[1];out=args.output.resolve();dest=out/'DirectNavigationGuidance';dest.mkdir(parents=True,exist_ok=True)
for n in ('ServerClient.exe','Client.exe','Server.exe'):shutil.copy2(args.binaries/n,dest/n)
runtime=dest/'runtime';runtime.mkdir(exist_ok=True);shutil.copy2(root/'assets/mayara-server.exe',runtime/'mayara-server.exe')
with zipfile.ZipFile(root/'assets/gdal-runtime.zip')as z:z.extractall(runtime/'gdal')
shutil.copytree(root/'licenses',dest/'licenses',dirs_exist_ok=True)
for a,b in [('LICENSE','LICENSE'),('docs/OPERATING_050.md','Read_Me.md'),('docs/RELEASE_050.md','Release_Notes.md')]:shutil.copy2(root/a,dest/b)
manifest={f.relative_to(dest).as_posix():hashlib.sha256(f.read_bytes()).hexdigest()for f in sorted(dest.rglob('*'))if f.is_file()and f.name!='SHA256SUMS.json'}
(dest/'SHA256SUMS.json').write_text(json.dumps(manifest,indent=2)+'\n')
def archive(path,folder,exclude=()):
 temp=path.with_suffix('.zip.new')
 with zipfile.ZipFile(temp,'w',zipfile.ZIP_DEFLATED,compresslevel=6,strict_timestamps=False)as z:
  for f in sorted(folder.rglob('*')):
   if folder==root and f.is_relative_to(out):continue
   if f.is_file()and not any(v in f.relative_to(folder).parts for v in exclude):z.write(f,pathlib.Path(folder.name)/f.relative_to(folder))
 with zipfile.ZipFile(temp)as z:assert z.testzip()is None
 os.replace(temp,path)
archive(out/'DNG_Rust_Windows.zip',dest)
archive(out/'DNG_Rust_Source.zip',root,('target','.git','__pycache__','qa040'))
shutil.copy2(root/'docs/OPERATING_050.md',out/'DNG_Rust_Quick_Start.md')
print(json.dumps({f.name:{'bytes':f.stat().st_size,'sha256':hashlib.sha256(f.read_bytes()).hexdigest()}for f in out.glob('DNG_Rust_*')},indent=2))
