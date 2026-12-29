"""Inspect an Aero render against a reference using decoded frame timestamps."""
import argparse
from bisect import bisect_left
import csv
import json
from pathlib import Path
import subprocess
import sys

import cv2 as cv
import numpy as np


def times(path):
    output = subprocess.check_output([
        "ffprobe","-v","error","-select_streams","v:0","-show_frames",
        "-show_entries","frame=best_effort_timestamp_time","-of","json",str(path)])
    data = [float(record["best_effort_timestamp_time"]) for record in json.loads(output)["frames"]]
    if len(data) < 2 or any(i >= j for i, j in zip(data, data[1:])):
        raise ValueError(f"need strictly increasing presentation timestamps in {path}")
    return np.array(data) - data[0]


def nearest(ts, t):
    i = bisect_left(ts, t)
    if i == 0:
        return 0
    if i == len(ts) or t - ts[i-1] <= ts[i] - t:
        return i - 1
    return i


def square(frame):
    h, w = frame.shape[:2]
    scale = 540 / max(h, w)
    a,b = max(1,round(w*scale)),max(1,round(h*scale))
    canvas = np.zeros((540,540,3),np.uint8)
    x,y = (540-a)//2,(540-b)//2
    canvas[y:y+b,x:x+a] = cv.resize(frame,(a,b),interpolation=cv.INTER_AREA)
    return canvas


# Movement is measured between pictures this far apart, so that films with other frame rates compare.
BEAT = 1/12


def ninth(row, col, size):
    k = size//3
    return slice(row*k, row*k+k), slice(col*k, col*k+k)


def movement(steps, start, stop):
    """How much each ninth changes from one beat to the next between two cuts, in levels of 255."""
    inside = [d for t, d in steps if start+BEAT*1.5 < t < stop-BEAT*.5]
    return np.mean(inside, axis=0) if inside else None


def still(a, b, sections):
    """The ninths of each shot, with how much of the reference's movement the render has. 1 is the same."""
    out = []
    for start, stop in zip(sections, sections[1:]):
        u, v = movement(a, start, stop), movement(b, start, stop)
        if u is None or v is None:
            continue
        for row in range(3):
            for col in range(3):
                here, there = float(u[row, col]), float(v[row, col])
                out.append(dict(from_s=start, to_s=round(stop, 3), zone=["top", "middle", "bottom"][row]+" "+["left", "middle", "right"][col],
                                source=round(here, 2), render=round(there, 2), part=round(there/max(here, .05), 2)))
    return out


def analyze(path, ts, samples, cuts):
    cap = cv.VideoCapture(str(path))
    indices = {nearest(ts, t) for t in samples}
    delta = []
    frames = {}
    previous = None
    steps, held, beat = [], None, -1
    for i in range(len(ts)):
        ok, raw = cap.read()
        if not ok:
            raise ValueError(f"frame {i} of {path} did not decode")
        small = cv.resize(raw, (90,90), interpolation=cv.INTER_AREA)
        delta.append(float(cv.absdiff(previous, small).mean()) if i else 0.)
        previous = small
        if int(ts[i]/BEAT+1e-6) > beat:
            beat = int(ts[i]/BEAT+1e-6)
            grey = cv.cvtColor(cv.resize(raw, (540,540), interpolation=cv.INTER_AREA), cv.COLOR_BGR2GRAY)
            if held is not None:
                d = cv.absdiff(held, grey)
                steps.append((float(ts[i]), np.array([[d[ninth(r, c, 540)].mean() for c in range(3)] for r in range(3)])))
            held = grey
        if i in indices:
            frames[i] = square(raw)
    cap.release()
    detected = []
    for t in cuts:
        here = nearest(ts,t)
        window = [i for i in range(max(1, here-8), min(len(ts), here+9))]
        if not window:
            raise ValueError("cut outside clip")
        peak = max(window,key=lambda k:delta[k])
        strong = delta[peak] > max(5., np.median([delta[i] for i in window])*4)
        detected.append(dict(expected_s=t, expected_frame=here, frame=peak if strong else None,
                             actual_s=float(ts[peak]) if strong else None, offset_frames=peak-here if strong else None))
    summary = dict(file=path.name,frames=len(ts), duplicates=sum(x==0 for x in delta[1:]),
                   duration_s=round(float(ts[-1]+np.median(np.diff(ts))),6),cuts=detected)
    return summary, frames, steps


def zones(a, b):
    """How the two differ in each ninth of the picture: brightness, colour and fine detail."""
    out = []
    a, b = (cv.cvtColor(im.astype(np.float32)/255, cv.COLOR_BGR2LAB) for im in (a, b))
    fine = [np.abs(cv.Laplacian(im[:, :, 0], cv.CV_32F)) for im in (a, b)]
    for row in range(3):
        for col in range(3):
            part = slice(row*180, row*180+180), slice(col*180, col*180+180)
            u, v = a[part].mean((0, 1)), b[part].mean((0, 1))
            detail = [float(f[part].mean()) for f in fine]
            out.append(dict(zone=["top", "middle", "bottom"][row]+" "+["left", "middle", "right"][col],
                            brighter=round(float(v[0]-u[0]), 2), redder=round(float(v[1]-u[1]), 2), yellower=round(float(v[2]-u[2]), 2),
                            detail=round(detail[1]/max(detail[0], .01), 2)))
    return out


def frame_pair(a, b, cols, height=310):
    def resize(im):
        return cv.resize(im,(height,height),interpolation=cv.INTER_AREA)
    out = np.zeros((height+43,height*2+3,3),np.uint8)
    out[:] = (37,25,16)
    out[43:,:height],out[43:,height+3:] = resize(a),resize(b)
    for j,label in enumerate(cols):
        cv.putText(out,label,(14+j*(height+3),28),cv.FONT_HERSHEY_SIMPLEX,.52,(245,237,224) if not j else (191,224,105),1,cv.LINE_AA)
    return out


def compare(a,b,dest,cuts,video=True):
    ta,tb=times(a),times(b)
    end=min(ta[-1],tb[-1])
    if any(t<=0 or t>end for t in cuts) or sorted(set(cuts))!=cuts:
        raise ValueError("cuts must be increasing and inside both videos")
    samples=np.arange(0,end+.00001,.5).tolist()
    if len(samples)>180:
        raise ValueError("compare a shorter clip (up to 90 seconds)")
    ra,frames_a,steps_a=analyze(a,ta,samples,cuts)
    rb,frames_b,steps_b=analyze(b,tb,samples,cuts)
    dest.mkdir(parents=True,exist_ok=False)
    (dest/"pairs").mkdir()
    sections=[0,*cuts,float(end)]
    hero={min(samples,key=lambda s:abs(s-.5*(start+stop))) for start,stop in zip(sections,sections[1:])}
    sheet=[]
    measures=[]
    ninths=[]
    for t in samples:
        i,j=nearest(ta,t),nearest(tb,t)
        u,v=frames_a[i],frames_b[j]
        pair=frame_pair(u,v,[f"Reference   {ta[i]:.3f}s   #{i}",f"Aero   {tb[j]:.3f}s   #{j}"],480)
        if t in hero:
            sheet.append(pair)
        name=f"pairs/{i:05}-{j:05}.jpg"
        if not cv.imwrite(str(dest/name),pair,[cv.IMWRITE_JPEG_QUALITY,93]):
            raise ValueError(f"could not save {name}")
        row=dict(time_s=t,source_frame=i,render_frame=j,source_s=float(ta[i]),render_s=float(tb[j]),pair=name,
                 source_luma=round(float(cv.cvtColor(u,cv.COLOR_BGR2GRAY).mean()),2),
                 render_luma=round(float(cv.cvtColor(v,cv.COLOR_BGR2GRAY).mean()),2))
        parts=zones(u,v)
        worst=max(parts,key=lambda z:abs(z["brighter"])+abs(z["redder"])+abs(z["yellower"]))
        row.update(worst_zone=worst["zone"],worst_brighter=worst["brighter"],detail=round(float(np.median([z["detail"] for z in parts])),2))
        ninths.append(dict(time_s=t,zones=parts))
        measures.append(row)
    if not cv.imwrite(str(dest/"contact.jpg"),np.vstack(sheet),[cv.IMWRITE_JPEG_QUALITY,95]):
        raise ValueError("could not write the contact sheet")
    with (dest/"pairs.csv").open("w",newline="",encoding="utf-8") as f:
        writer=csv.DictWriter(f,fieldnames=list(dict.fromkeys(k for m in measures for k in m)))
        writer.writeheader()
        writer.writerows(measures)
    ok=all(c["offset_frames"]==0 for r in [ra,rb] for c in r["cuts"])
    moves=still(steps_a,steps_b,sections)
    report=dict(source=ra,render=rb,cuts_on_time=ok,grid="540x540",pairs=measures,zones=ninths,movement=moves)
    (dest/"report.json").write_text(json.dumps(report,indent=2,allow_nan=False),encoding="utf-8")
    if video:
        subprocess.run(["ffmpeg","-v","error","-n","-i",str(a),"-i",str(b),"-filter_complex",
            "[0:v]setpts=PTS-STARTPTS,fps=60,scale=600:600:flags=lanczos:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2,setsar=1[left];"+
            "[1:v]setpts=PTS-STARTPTS,fps=60,scale=600:600:flags=lanczos:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2,setsar=1[right];"+
            "[left][right]hstack=inputs=2:shortest=1,drawbox=x=599:y=0:w=2:h=600:t=fill:color=0x101922",
            "-an","-c:v","libx264","-preset","veryfast","-crf","16","-pix_fmt","yuv420p","-movflags","+faststart",
            str(dest/"comparison.mp4")],check=True)
    # Where most movement is missing, for those who read no further.
    calm=sorted(moves,key=lambda m:m["render"]-m["source"])[:5]
    return dict(report=str(dest/"report.json"),cuts_on_time=ok,too_still=[m for m in calm if m["part"]<.7])


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference",type=Path)
    parser.add_argument("render",type=Path)
    parser.add_argument("output",type=Path,help="new output folder")
    parser.add_argument("--cuts",type=lambda x:[float(s) for s in x.split(",")],default=[])
    parser.add_argument("--no-video",action="store_true")
    args=parser.parse_args()
    try:
        result=compare(args.reference.resolve(),args.render.resolve(),args.output.resolve(),args.cuts,not args.no_video)
        print(json.dumps(result))
        sys.exit(0 if result["cuts_on_time"] else 2)
    except (OSError,ValueError,subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
