"""Measurement of the two Lagoon landmarks at a canonical 540-pixel square."""
import cv2 as cv
import numpy as np

def ball(img):
    h,s,v=cv.split(cv.cvtColor(img,cv.COLOR_BGR2HSV))
    m=np.zeros(h.shape,np.uint8)
    m[331:535,358:]=1
    m &= (((h>3)&(h<37)&(s>115)&(v>135))|((v>181)&(s<83))).astype('uint8')
    c=max(cv.findContours(cv.morphologyEx(m,cv.MORPH_CLOSE,np.ones((4,4),np.uint8)),cv.RETR_EXTERNAL,cv.CHAIN_APPROX_NONE)[0],key=cv.contourArea)
    xy=c[:,0,:].astype(float)
    x,y,r=460,436,69
    for j in range(5):
        u,z=xy.T
        q=xy[(u>363)&(u<537)&(z<y+16)&(np.abs(np.hypot(u-x,z-y)-r)<(27 if j==0 else 6))]
        if len(q)<21: raise ValueError('Ball contour lost')
        u,z=q.T
        x,y,t=np.linalg.lstsq(np.c_[2*u,2*z,0*u+1],u*u+z*z,rcond=None)[0]
        r=np.sqrt(x*x+y*y+t)
    return [x,y,r]
def duck(img):
    h,s,v=cv.split(cv.cvtColor(img,cv.COLOR_BGR2HSV))
    m=((h>14)&(h<36)&(s>148)&(v>180)).astype('uint8')
    cs=cv.findContours(m[277:426,235:455],cv.RETR_EXTERNAL,cv.CHAIN_APPROX_SIMPLE)[0]
    x,y,w,h=cv.boundingRect(max(cs,key=cv.contourArea))
    return [235+x+w/2,277+y+h/2,w,h]
