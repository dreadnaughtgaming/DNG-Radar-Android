"""Generate a synthetic MBTiles fixture. Not a navigational chart."""
import sqlite3,io,math,pathlib,sys
from PIL import Image,ImageDraw
path=pathlib.Path(sys.argv[1]);path.unlink(missing_ok=True)
c=sqlite3.connect(path);c.executescript('CREATE TABLE metadata(name TEXT,value TEXT); CREATE TABLE tiles(zoom_level INTEGER,tile_column INTEGER,tile_row INTEGER,tile_data BLOB); CREATE UNIQUE INDEX tile_index ON tiles(zoom_level,tile_column,tile_row);')
c.executemany('INSERT INTO metadata VALUES(?,?)',[('name','SYNTHETIC QA CHART — not for navigation'),('format','png'),('bounds','3.5,51.7,4.5,52.3')])
for z,span in [(9,2),(10,3),(11,5),(12,8)]:
 n=2**z;x=int((4+180)/360*n);y=int((1-math.asinh(math.tan(math.radians(52)))/math.pi)/2*n)
 for tx in range(x-span,x+span+1):
  for ty in range(y-span,y+span+1):
   image=Image.new('RGB',(256,256),(15,44,59));d=ImageDraw.Draw(image)
   if tx>x:d.polygon([(160,0),(190,80),(140,180),(120,256),(256,256),(256,0)],fill=(77,91,81),outline=(166,168,126))
   for p in range(0,256,64):d.line((p,0,p,256),fill=(24,60,73));d.line((0,p,256,p),fill=(24,60,73))
   d.text((12,12),f'SYNTHETIC QA\nz{z} / {tx} / {ty}',fill=(107,157,175));b=io.BytesIO();image.save(b,format='PNG');c.execute('INSERT INTO tiles VALUES(?,?,?,?)',(z,tx,n-1-ty,b.getvalue()))
c.commit();print('Synthetic tiles:',c.execute('SELECT count(*) FROM tiles').fetchone()[0])
