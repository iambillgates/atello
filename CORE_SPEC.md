Atello-Pipe (Z-up,m,#comment,1 stmt/line,| continues)
name=expr|op #part;_x=local;define once,before use
n=2*3+1 #+-*/ sqrt sin cos tan asin acos atan atan2 abs pi;pts=[(x,y,z)..] reusable
PRIM at=(x,y,z),z0=bottom: box(sx,sy,sz) cyl(r,h,segs=32,axis=z)
cone(r0,r1,h) sphere(r) extrude2d([(x,y)..],z0,z1,holes=[..]) revolve([(r,z)..])
card(w,h=w) tube(points,r=|r0/r1/radii,smooth=N) arc(center,radius,tube_r,a0,a1)
text("..",size=.2,depth=.02)
OPS move(x,y,z) rot(deg) scale(s|sx,sy,sz) mirror(x|y|z) add(m,at=[..])
cut|union|intersect(m,at=) bevel(edges=all|[(i,j)..],width,segments=1..128)
array(n,step,colors,seed,jitter_*) radial(n,radius,axis,start,face_out,center,colors)
scatter(n,seed,area|radius,min_dist,scale,rot_y,tilt,colors,instances,exclude,exclude_rect)
scatter3d(n,seed,center|centers,radii,shell,scale,instances) jitter(seed,pos,rot,scale)
mat(name,color,metallic,roughness,emissive,texture_scale,seed,texture=plaster|concrete|wood|
bark|ground|brick|roof_tile|stone|metal_plate|fabric|leaf|sakura|needle|grass)
CLI check|eval--out glb|inspect|render png|mcp
Check first;read validation=VALID/INVALID(cards INVALID);
CSG closed/outward;dup/unknown=error;colours sRGB 0..1;bevel ends need 3 feature edges
