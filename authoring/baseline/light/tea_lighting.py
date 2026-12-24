"""Mount real finite aperture light above the covered atrium. Illuminate the SHŌJI paper from the outward side,
in the new teahouse room only. Uses data settings, never pixels, post grades or source reference imagery."""
import math
def apply(s):
 T={t['id']:t for t in s['templates']}; L=s['lights'];D=L['daylight'];C='glass-sapphire-outer';K='glass-sapphire-skirt'
 if C not in T or 'geo-shoji-paper' not in T:return
 T[C].update(finish='laminated-glass',surface_roughness=.36,tint_srgb=[184,209,238])
 if K in T:T[K].update(finish='laminated-glass',surface_roughness=.61,tint_srgb=[81,135,122])
 if 'geo-sapphire-sides'in T:T['geo-sapphire-sides'].update(tint_srgb=[113,142,131],surface_roughness=.57)
 T['geo-shoji-paper'].update(finish='paper-screen',surface_roughness=.84)
 # Only replace the earlier art's portable lamp at the pod front, not any unrelated new practical.
 # Porous sky glow transmission and the reflector cup in the canopy use this same real light in scene space.
 anchor=[-2.26,1.76,-5.73]
 if len(L.get('local_lights',[]))>=4:
  old=L['local_lights'][-1]
  if all(abs(x-y)<.02 for x,y in zip(old['position'],anchor)):
   L['local_lights'][-1]={'position':[-2.123,14.3,-8.72],'color':[.90,.94,1.0],'radius':15.9324,'power':5.2,'softness':1.04}
 # Actual rear and side paper fixtures. Signed facing emits into the back of the screen.
 # Counterfactual renders turning off either paper or fixture both lose the rear wall lift.
 def pt(x,y,z): h=.752;return [round(-5.888493+x*math.cos(h)+z*math.sin(h),4),y,round(-11.093835-x*math.sin(h)+z*math.cos(h),4)]
 def v(x,y,z):h=.752;return[round(x*math.cos(h)+z*math.sin(h),4),y,round(-x*math.sin(h)+z*math.cos(h),4)]
 sections=[dict(a=pt(-1.95,2.62,-2.20),b=pt(.16,2.38,-2.21),color=[1.,.933,.79],radius=.72,power=2.9,range=3.65,facing=v(0.,-.05,1.)),dict(a=pt(3.37,2.46,-.71),b=pt(3.37,2.31,.9),color=[.97,.93,.78],radius=.70,power=1.711,range=2.85,facing=v(-1.,-.05,0.))]
 for seg in sections:
  if seg not in D['strips'] and len(D['strips'])<8:D['strips'].append(seg)
