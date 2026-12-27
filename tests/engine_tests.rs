use image::{ImageBuffer,Rgb};use std::time::{SystemTime,UNIX_EPOCH};
use image_converter::engine::{decoder,pipeline};
use image_converter::domain::conversion::{ConversionSettings,OutputFormat};
fn len(p:&std::path::Path)->u64{std::fs::metadata(p).unwrap().len()}
fn dimensions(p:&std::path::Path)->anyhow::Result<(u32,u32)>{decoder::header(p).map(|h|(h.0,h.1))}
#[test] fn decodes_png_dimensions(){let dir=std::env::temp_dir().join(format!("img-conv-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir_all(&dir).unwrap();let p=dir.join("sample.png");let img=ImageBuffer::from_pixel(16,12,Rgb([20u8,40,60]));img.save(&p).unwrap();assert_eq!(dimensions(&p).unwrap(),(16,12));let _=std::fs::remove_dir_all(dir);}
#[test] fn converts_to_webp(){let dir=std::env::temp_dir().join(format!("img-conv-out-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir_all(&dir).unwrap();let input=dir.join("sample.png");let img=ImageBuffer::from_pixel(16,12,Rgb([20u8,40,60]));img.save(&input).unwrap();let settings=ConversionSettings{format:OutputFormat::WebP,output_dir:Some(dir.join("out")),..Default::default()};let result=pipeline::convert(&input,&settings,None).unwrap();assert!(result.exists());let _=std::fs::remove_dir_all(dir);}
#[test] fn a_size_limit_shrinks_and_keeps_the_shape(){
    let dir=std::env::temp_dir().join(format!("img-conv-max-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let input=dir.join("p.png");
    ImageBuffer::from_fn(64,32,|x,y|Rgb([x as u8*4,y as u8*8,90u8])).save(&input).unwrap();
    for (max,size) in [((Some(32),None),(32,16)),((Some(64),Some(8)),(16,8)),((Some(500),Some(500)),(64,32))]{
        let s=ConversionSettings{max_width:max.0,max_height:max.1,output_dir:Some(dir.join("out")),..Default::default()};
        assert_eq!(dimensions(&pipeline::convert(&input,&s,None).unwrap()).unwrap(),size,"{max:?}");
    }
    let _=std::fs::remove_dir_all(dir);
}
#[test] fn compression_modes_shrink(){
    use image_converter::{engine::encoder,domain::conversion::Compression};
    let img=image::DynamicImage::ImageRgb8(ImageBuffer::from_fn(256,256,|x,y|Rgb([(x*y%256) as u8,(x^y) as u8,(x+y) as u8])));
    let base=ConversionSettings{format:OutputFormat::WebP,..Default::default()};
    let balanced=encoder::encode_bytes(&img,&base,base.quality).unwrap();
    let small=encoder::encode_bytes(&img,&ConversionSettings{compression:Compression::Smallest,..base.clone()},base.quality).unwrap();
    assert!(small.len()<=balanced.len());
    let kb=(balanced.len()/2/1024).max(1);
    let out=encoder::encode(&img,&ConversionSettings{compression:Compression::TargetKb(kb as u32),..base}).unwrap();
    assert!(out.len()<=kb*1024);
}
#[test] fn avif_roundtrip(){
    let dir=std::env::temp_dir().join(format!("img-conv-avif-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let input=dir.join("a.png");
    ImageBuffer::from_fn(48,32,|x,y|Rgb([x as u8*5,y as u8*7,120u8])).save(&input).unwrap();
    let s=ConversionSettings{format:OutputFormat::Avif,output_dir:Some(dir.join("out")),..Default::default()};
    let out=pipeline::convert(&input,&s,None).unwrap();
    assert_eq!(dimensions(&out).unwrap(),(48,32));
    assert_eq!(decoder::decode(&out).unwrap().width(),48);
    let _=std::fs::remove_dir_all(dir);
}
/// Manual benchmark: IMG_BENCH=<image> cargo test --release --test engine_tests bench_big -- --ignored --nocapture
#[test] #[ignore] fn bench_big(){
    use image_converter::domain::conversion::Compression;
    let input=std::path::PathBuf::from(std::env::var("IMG_BENCH").expect("set IMG_BENCH"));
    let size=std::fs::metadata(&input).unwrap().len() as f64/1048576.0;
    let out=std::env::temp_dir().join("img-conv-bench");
    for format in [OutputFormat::WebP,OutputFormat::Avif]{
        for mode in [Compression::Balanced,Compression::Smallest,Compression::TargetKb(500)]{
            let s=ConversionSettings{format,compression:mode,output_dir:Some(out.clone()),..Default::default()};
            let t=std::time::Instant::now();
            let r=pipeline::convert(&input,&s,None).unwrap();
            let dec=decoder::decode(&r).unwrap();
            println!("{:?} {:?}: {:.1} MB -> {:.2} MB ({:.1}%) in {:.1}s, decodes {}x{}",format,mode,size,len(&r) as f64/1048576.0,
                len(&r) as f64/1048576.0/size*100.0,t.elapsed().as_secs_f32(),dec.width(),dec.height());
        }
    }
    let _=std::fs::remove_dir_all(out);
}
#[test] fn converts_between_all_formats(){
    let dir=std::env::temp_dir().join(format!("img-conv-all-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let input=dir.join("src.png");
    ImageBuffer::from_fn(300,200,|x,y|Rgb([x as u8,y as u8,128u8])).save(&input).unwrap();
    for f in OutputFormat::ALL{
        let out=pipeline::convert(&input,&ConversionSettings{format:f,output_dir:Some(dir.join("out")),..Default::default()},None).unwrap();
        let (w,h)=dimensions(&out).unwrap_or_else(|e|panic!("{f:?}: {e}"));
        assert_eq!((w,h),if f==OutputFormat::Ico{(256,171)}else{(300,200)},"{f:?}");
        // every output can be fed back in, and `Same` keeps the format
        let again=pipeline::convert(&out,&ConversionSettings{output_dir:Some(dir.join("again")),..Default::default()},None).unwrap();
        assert_eq!(again.extension(),out.extension(),"{f:?}");
        assert!(len(&again)<=len(&out),"{f:?} grew when compressed in place");
    }
    let _=std::fs::remove_dir_all(dir);
}
