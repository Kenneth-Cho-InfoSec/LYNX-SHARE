use lynx_fx::convolver_fx::*;
fn pb(name:&str, v:&[f32]){ print!("{} {}", name, v.len()); for f in v { print!(" {:08x}", f.to_bits()); } println!(); }
#[test]
fn dump(){
 let pts = vec![EnvPoint{dt:0.0,y:0.5,tension:0.0,mode:0},EnvPoint{dt:0.3,y:0.75,tension:0.5,mode:10},EnvPoint{dt:0.4,y:0.25,tension:-0.3,mode:1},EnvPoint{dt:0.3,y:0.6,tension:0.2,mode:9}];
 pb("EQLEV",&eq_curve_levels(&pts,17));
 let mut ir=Audio{rate:44100.0,l:vec![0.0;400],r:vec![0.0;400]};
 for i in 0..400 { ir.l[i]=(((i*37%101) as i32-50) as f32)/80.0; ir.r[i]=(((i*53%89) as i32-44) as f32)/70.0; }
 ir.l[5]=1.0; ir.r[5]=0.5;
 let mut s=State::default(); s.knobs=[0,100,0,0,1000]; s.flags=[0,0,0,1];
 let k=build_kernel(&s,&ir,44100).unwrap(); pb("KERN_L",&k.l); pb("KERN_R",&k.r); println!("KERN_TAIL {}",k.tail);
 let mut s2=State::default(); s2.knobs=[0,0,0,0,700]; s2.envelopes[4]=pts.clone();
 let k2=build_kernel(&s2,&ir,48000); if let Some(k2)=k2 { pb("EQKERN_L",&k2.l); pb("EQKERN_R",&k2.r); println!("EQKERN_TAIL {}",k2.tail); }
 // blend/speed kernels lengths/tails
 for blend in [0,500] { for speedk in [0,250] { let mut ss=State::default(); ss.knobs=[0,100,blend,speedk,1000]; ss.flags=[0,0,0,1]; if let Some(kk)=build_kernel(&ss,&ir,44100){ println!("BLEND {} SPEED {} len {} tail {}",blend,speedk,kk.l.len(),kk.tail); if blend==500&&speedk==250 { pb("BS_L",&kk.l[..20]); } } } }
 {
   let mut k=Kernel{l:vec![0.0;300],r:vec![0.0;300],tail:300};
   k.l[0]=0.25; k.l[129]=0.5; k.l[299]=-0.125; k.r=k.l.clone(); k.r[129]=-0.5;
   let mut e=Engine::new(); e.set_rate(44100); e.set_kernel(&k); e.set_params(&[0,1000,0,0]); e.reset(false);
   let mut l:Vec<f32>=(0..512).map(|i|(((i*11)%13) as i32-6) as f32/8.0).collect();
   let mut r:Vec<f32>=(0..512).map(|i|(((i*7)%9) as i32-4) as f32/6.0).collect();
   e.process(&mut l,&mut r); pb("ENG_L",&l); pb("ENG_R",&r);
 }
 {
   let k=Kernel{l:vec![0.5,0.25],r:vec![-0.25,0.5],tail:2};
   let mut e=Engine::new(); e.set_rate(48000); e.set_kernel(&k); e.set_params(&[500,800,-400,600]); e.reset(true);
   let mut l:Vec<f32>=(0..64).map(|i|((i%9) as i32-4) as f32/5.0).collect();
   let mut r:Vec<f32>=(0..64).map(|i|((i%7) as i32-3) as f32/4.0).collect();
   e.process(&mut l,&mut r); pb("ENG2_L",&l); pb("ENG2_R",&r);
   let mut l2:Vec<f32>=(0..64).map(|i|((i%5) as i32-2) as f32/3.0).collect();
   let mut r2:Vec<f32>=(0..64).map(|i|((i%11) as i32-5) as f32/6.0).collect();
   e.process(&mut l2,&mut r2); pb("ENG2B_L",&l2); pb("ENG2B_R",&r2);
 }
}
