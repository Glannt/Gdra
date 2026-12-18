use image::{ImageBuffer,Rgb};use std::time::{SystemTime,UNIX_EPOCH};
use image_converter::engine::{decoder,processor};
use image_converter::models::conversion::{ConversionSettings,OutputFormat};
#[test] fn decodes_png_dimensions(){let dir=std::env::temp_dir().join(format!("img-conv-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir_all(&dir).unwrap();let p=dir.join("sample.png");let img=ImageBuffer::from_pixel(16,12,Rgb([20u8,40,60]));img.save(&p).unwrap();let info=decoder::inspect(&p).unwrap();assert_eq!((info.width,info.height),(16,12));let _=std::fs::remove_dir_all(dir);}
#[test] fn converts_to_webp(){let dir=std::env::temp_dir().join(format!("img-conv-out-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir_all(&dir).unwrap();let input=dir.join("sample.png");let img=ImageBuffer::from_pixel(16,12,Rgb([20u8,40,60]));img.save(&input).unwrap();let settings=ConversionSettings{format:OutputFormat::WebP,output_dir:Some(dir.join("out")),..Default::default()};let result=processor::convert_one(&input,&settings).unwrap();assert!(result.output_path.exists());let _=std::fs::remove_dir_all(dir);}
#[test] fn preview_renders_webp_and_cleans_scratch(){
    use image_converter::engine::preview;
    let dir=std::env::temp_dir().join(format!("img-conv-prev-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let input=dir.join("p.png");
    ImageBuffer::from_fn(64,32,|x,y|Rgb([x as u8*4,y as u8*8,90u8])).save(&input).unwrap();
    let scratch=dir.join("scratch");
    let s=ConversionSettings{max_width:Some(32),..Default::default()};
    let out=preview::render(&input,&s,&scratch).unwrap();
    assert_eq!(out.original_size,(64,32));
    assert_eq!(out.output_size,(32,16));
    assert!(out.compressed.is_some() && out.output_bytes>0);
    assert!(!scratch.exists());
    assert_eq!(preview::fit_within(4000,3000,Some(1920),Some(1080)),(1440,1080));
    let _=std::fs::remove_dir_all(dir);
}
#[test] fn compression_modes_shrink(){
    use image_converter::{engine::encoder,models::conversion::Compression};
    let img=image::DynamicImage::ImageRgb8(ImageBuffer::from_fn(256,256,|x,y|Rgb([(x*y%256) as u8,(x^y) as u8,(x+y) as u8])));
    let base=ConversionSettings{format:OutputFormat::WebP,..Default::default()};
    let balanced=encoder::encode_bytes(&img,&base,base.quality).unwrap();
    let small=encoder::encode_bytes(&img,&ConversionSettings{compression:Compression::Smallest,..base.clone()},base.quality).unwrap();
    assert!(small.len()<=balanced.len());
    let dir=std::env::temp_dir().join(format!("img-conv-target-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    let out=dir.join("t.webp");
    let limit=balanced.len()/2;
    encoder::encode(&img,&out,&ConversionSettings{compression:Compression::TargetKb((limit/1024).max(1) as u32),..base}).unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() as usize<=(limit/1024).max(1)*1024);
    let _=std::fs::remove_dir_all(dir);
}
#[test] fn avif_roundtrip_and_preview(){
    use image_converter::engine::{decoder,preview};
    let dir=std::env::temp_dir().join(format!("img-conv-avif-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let input=dir.join("a.png");
    ImageBuffer::from_fn(48,32,|x,y|Rgb([x as u8*5,y as u8*7,120u8])).save(&input).unwrap();
    let s=ConversionSettings{format:OutputFormat::Avif,output_dir:Some(dir.join("out")),..Default::default()};
    let out=processor::convert_one(&input,&s).unwrap();
    assert_eq!(decoder::dimensions(&out.output_path).unwrap(),(48,32));
    assert_eq!(decoder::decode(&out.output_path).unwrap().width(),48);
    let p=preview::render(&input,&s,&dir.join("scratch")).unwrap();
    assert!(p.compressed.is_some());
    let _=std::fs::remove_dir_all(dir);
}
/// Manual benchmark: IMG_BENCH=<image> cargo test --release --test engine_tests bench_big -- --ignored --nocapture
#[test] #[ignore] fn bench_big(){
    use image_converter::models::conversion::Compression;
    let input=std::path::PathBuf::from(std::env::var("IMG_BENCH").expect("set IMG_BENCH"));
    let size=std::fs::metadata(&input).unwrap().len() as f64/1048576.0;
    let out=std::env::temp_dir().join("img-conv-bench");
    for format in [OutputFormat::WebP,OutputFormat::Avif]{
        for mode in [Compression::Balanced,Compression::Smallest,Compression::TargetKb(500)]{
            let s=ConversionSettings{format,compression:mode,output_dir:Some(out.clone()),overwrite:true,..Default::default()};
            let t=std::time::Instant::now();
            let r=processor::convert_one(&input,&s).unwrap();
            let dec=image_converter::engine::decoder::decode(&r.output_path).unwrap();
            println!("{:?} {:?}: {:.1} MB -> {:.2} MB ({:.1}%) in {:.1}s, decodes {}x{}",format,mode,size,r.output_bytes as f64/1048576.0,
                r.output_bytes as f64/1048576.0/size*100.0,t.elapsed().as_secs_f32(),dec.width(),dec.height());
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
        let out=processor::convert_one(&input,&ConversionSettings{format:f,output_dir:Some(dir.join("out")),..Default::default()}).unwrap();
        let (w,h)=decoder::dimensions(&out.output_path).unwrap_or_else(|e|panic!("{f:?}: {e}"));
        assert_eq!((w,h),if f==OutputFormat::Ico{(256,171)}else{(300,200)},"{f:?}");
        // every output can be fed back in, and `Same` keeps the format
        let again=processor::convert_one(&out.output_path,&ConversionSettings{output_dir:Some(dir.join("again")),..Default::default()}).unwrap();
        assert_eq!(again.output_path.extension(),out.output_path.extension(),"{f:?}");
        assert!(again.output_bytes<=out.output_bytes,"{f:?} grew when compressed in place");
    }
    let _=std::fs::remove_dir_all(dir);
}
