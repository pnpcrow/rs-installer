// Rebuild the embedded Windows icon from the vector source using the same
// local Chromium installation as the Studio tests. No network requests.
const fs=require('node:fs');
const {chromium}=require('playwright');
const sizes=[16,20,24,32,40,48,64,96,128,256];
async function main(){
  const browser=await chromium.launch();
  try{
    const page=await browser.newPage();
    const images=await page.evaluate(async ([svg,sizes])=>{
      const image=new Image();
      image.src='data:image/svg+xml;base64,'+svg;
      await image.decode();
      return sizes.map(size=>{
        const canvas=document.createElement('canvas');
        canvas.width=canvas.height=size;
        const ctx=canvas.getContext('2d');
        ctx.imageSmoothingQuality='high';
        ctx.drawImage(image,0,0,size,size);
        return canvas.toDataURL('image/png').split(',')[1];
      });
    },[fs.readFileSync('artwork/studio.svg').toString('base64'),sizes]);
    const header=Buffer.alloc(6+sizes.length*16);
    header.writeUInt16LE(1,2);
    header.writeUInt16LE(sizes.length,4);
    let offset=header.length;
    const frames=images.map((image,i)=>{
      const data=Buffer.from(image,'base64');
      const idx=6+i*16;
      header[idx]=header[idx+1]=sizes[i]%256;
      header.writeUInt16LE(1,idx+4);
      header.writeUInt16LE(32,idx+6);
      header.writeUInt32LE(data.length,idx+8);
      header.writeUInt32LE(offset,idx+12);
      offset+=data.length;
      return data;
    });
    fs.writeFileSync('ui/assets/studio.ico',Buffer.concat([header,...frames]));
    fs.writeFileSync('artwork/studio.png',frames.at(-1));
  }finally{await browser.close();}
}
main().catch(err=>{console.error(err);process.exitCode=1;});
