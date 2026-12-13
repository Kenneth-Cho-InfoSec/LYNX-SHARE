use lynx_dsp_c::emphasis_engine::Engine;
struct Rng(u32);
impl Rng { fn rnd(&mut self)->f32{ self.0=self.0.wrapping_mul(1664525).wrapping_add(1013904223); let u=(self.0>>9) as f32; let x=u*(1.0f32/16777216.0); x*1.6-0.8 } }
fn dump(name:&str,p:&[f32]){ print!("{name}"); for v in p { print!(" {:08x}", v.to_bits()); } println!(); }
fn run_case(id:i32,sr:f32,ep:[f32;28],seed:u32,extra:i32){
    let mut e=Engine::new(); e.prepare(sr,512);
    for k in 0..=12 { e.set_param(k,ep[k as usize]); }
    e.set_param(25,ep[25]); e.set_param(27,ep[27]); e.set_param(26,ep[26]);
    println!("case{id} latency {} latencyFor {}", e.latency(), Engine::latency_for(sr,&ep));
    let mut rng=Rng(seed);
    for (b,&n) in [512usize,512,100].iter().enumerate(){
        let mut l:Vec<f32>=(0..n).map(|_|rng.rnd()).collect();
        let mut r:Vec<f32>=(0..n).map(|_|rng.rnd()).collect();
        let (il,ir)=(l.clone(),r.clone());
        e.process(&il,&ir,&mut l,&mut r,n);
        dump(&format!("case{id} b{b} l"),&l); dump(&format!("case{id} b{b} r"),&r);
    }
    if extra>=0 {
        e.set_param(11,extra as f32);
        for b in 0..4 {
            let n=512;
            let mut l:Vec<f32>=(0..n).map(|_|rng.rnd()*0.01).collect();
            let mut r:Vec<f32>=(0..n).map(|_|rng.rnd()*0.01).collect();
            let (il,ir)=(l.clone(),r.clone());
            e.process(&il,&ir,&mut l,&mut r,n);
            dump(&format!("case{id} dfr{b} l"),&l);
        }
        println!("case{id} after-defer latency {}", e.latency());
    }
}
fn main(){ lynx_dsp::ildsp_math::set_force_no_fma(true);
    let mut ep=[0f32;28]; ep[7]=1.;ep[8]=1.;ep[9]=-0.2;ep[11]=2.;ep[12]=7.;ep[26]=1.;ep[27]=1.; run_case(1,48000.,ep,111,-1);
    let mut ep=[0f32;28]; ep[2]=1.;ep[3]=1.;ep[4]=1.;ep[5]=2.;ep[6]=6.;ep[7]=0.5;ep[8]=0.5;ep[9]=-1.;ep[11]=1.;ep[12]=3.;ep[27]=1.; run_case(2,44100.,ep,222,3);
    let mut ep=[0f32;28]; ep[2]=2.;ep[3]=1.;ep[5]=1.;ep[6]=-3.;ep[7]=0.8;ep[8]=0.3;ep[9]=-0.5;ep[10]=1.;ep[11]=4.;ep[12]=0.;ep[25]=1.;ep[26]=1.; run_case(3,48000.,ep,333,-1);
    let mut ep=[0f32;28]; ep[0]=1.;ep[5]=3.;ep[8]=0.9;ep[11]=0.;ep[12]=9.;ep[27]=1.; run_case(4,96000.,ep,444,-1);
}
